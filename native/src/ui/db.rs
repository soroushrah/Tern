//! The Database view: connections (left: connection → databases → tables and views), tabs of table views and SQL
//! consoles (right), the results grid, Commit / Roll back for manual commit, and the questions asked before a risky
//! statement runs (no WHERE, a prod database, a schema change that commits at once). Every action is a request that runs
//! on this Mac or, for a remote project's connection, on the other Mac (core::db::ops).
#[allow(unused_imports)] use crate::ui::parts::{CLAUDE, OVER, VIEW};
use crate::core::db::config::{DbConn, Engine, Env};
use crate::core::db::driver::{Describe, Rows, TableInfo};
use crate::core::db::ops::DbOp;
use crate::core::db::safety::{self, Kind};
use crate::theme::{Theme, MONO};
use crate::ui::kit::*;
use crate::ui::shell::Workspace;
use gpui_component::input::{Editor, EditorState, Input, InputState};
use gpui_component::Sizable;
use gpui_kit::prelude::*;
use gpui_kit::{div, AnyElement, Context, Entity, FontWeight, SharedString, Window};
use crate::ui::kit::px;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};

/// Rows fetched at a time (the grid only draws what is on screen).
pub const PAGE: usize = 500;

#[derive(Default)]
pub struct DbState {
    pub expanded: HashSet<String>,
    pub databases: HashMap<String, Result<Vec<String>, String>>,
    /// "conn\u{1}db" → its tables and views
    pub tables: HashMap<String, Vec<TableInfo>>,
    pub busy: HashSet<String>,
    /// (0.15.0) a type being set up on the machine that opens the connection (DuckDB's engine, Oracle's client): its
    /// step ("Downloading DuckDB… 12 of 26 MB"), by connection ("test": the dialog's Test), shown while it waits
    pub setup: HashMap<String, String>,
    pub tabs: Vec<DbTab>,
    pub active: Option<String>,
    /// manual commit: (a transaction is open, changes waiting)
    pub tx: HashMap<String, (bool, u32)>,
    /// (0.11.0) on a Tern Server: changes waiting on a connection that are another person's (their name)
    pub tx_by: HashMap<String, String>,
    pub dlg: Option<ConnDlg>,
    pub search: Option<Entity<InputState>>,
    pub confirm: Option<Confirm>,
    /// an edited connection that is saved once its changes are committed
    pub save_after: Option<String>,
    /// statements you ran: (connection, sql, ok, ms)
    pub history: Vec<(String, String, bool, u64)>,
    /// quitting with changes not committed was answered
    pub quit_ok: bool,
    /// a console's Save: its name box
    pub saving: Option<(String, Entity<InputState>)>,
    /// a console shows the history instead of its result
    pub show_history: HashSet<String>,
    /// a console's connection or database list is open: (tab, "conn" | "db", where it was clicked)
    pub picker: Option<(String, &'static str, gpui_kit::Point<gpui_kit::Pixels>)>,
    /// a cell's menu (right click): (tab, row, column, where)
    pub menu: Option<(String, usize, usize, gpui_kit::Point<gpui_kit::Pixels>)>,
    /// the tabs are hidden (rail button): Claude or the terminal takes the middle, the connections stay on the left
    pub hide_tabs: bool,
    /// Run all: the statements still to run, by tab
    pub queue: HashMap<String, Vec<String>>,
    /// projects whose saved consoles were opened again
    pub restored: HashSet<String>,
    /// this Mac's connections (the store file, read again when another window changes it)
    pub store: DbStore,
    pub store_at: Option<std::time::SystemTime>,
    /// the store's file, fixed when the window opened (like its state file)
    pub store_path: std::path::PathBuf,
    /// other Macs' stores (their remote projects' connections), by Mac ID; when each was last asked
    pub remote_store: HashMap<String, DbStore>,
    pub remote_asked: HashMap<String, std::time::Instant>,
    /// (0.14.0) completion's names (ui/dbcomplete.rs): columns and foreign keys by "conn\u{1}db\u{1}table", routines by
    /// "conn\u{1}db"; loads that failed and when each load was asked (by its request tag)
    pub ac_cols: HashMap<String, crate::core::db::complete::TableCols>,
    pub ac_routines: HashMap<String, Vec<(String, String)>>,
    pub ac_failed: HashMap<String, std::time::Instant>,
    pub ac_asked: HashMap<String, std::time::Instant>,
    /// (0.14.0) Enter in the type picker's search
    pub pick_sub: Option<gpui_kit::Subscription>,
    /// (0.14.0) a record written as JSON (ui/dbkinds.rs); boxes' Enter
    pub rec: Option<crate::ui::dbkinds::RecEdit>,
    pub subs: Vec<gpui_kit::Subscription>,
}

pub use crate::core::db::store::SavedConsole;
use crate::core::db::store::{self as dbstore, DbStore};
use crate::core::store::Project;

/// Where a project's connections are kept: (the other Mac's ID, its folder) for a remote project; None: this Mac.
fn db_where(root: &str) -> Option<(String, String)> { crate::core::remote::split(root).map(|(m, p)| (m.to_string(), p.to_string())) }

pub enum TabKind { Table { db: String, table: String }, Console { db: String } }

pub struct DbTab {
    pub id: String,
    /// the project it belongs to (each project shows its own tabs)
    pub project: String,
    pub conn: String,
    /// a console's own commit mode (None: the connection's)
    pub auto: Option<bool>,
    pub title: String,
    pub kind: TabKind,
    pub rows: Option<Result<Rows, String>>,
    pub loading: bool,
    pub total: Option<u64>,
    pub offset: u64,
    pub order: Option<(String, bool)>,
    pub filter: Option<Entity<InputState>>,
    pub editor: Option<Entity<EditorState>>,
    /// cell edits waiting for Submit: (row, column) → new text (None: NULL)
    pub edits: BTreeMap<(usize, usize), Option<String>>,
    pub sel: Option<(usize, usize)>,
    pub editing: Option<(usize, usize, Entity<InputState>)>,
    pub describe: Option<Describe>,
    pub view: &'static str,
    /// a line under the toolbar: rows changed, a plan, an error
    pub msg: Option<(String, bool)>,
    /// (0.14.0) the statement running now (a schema change that worked makes the names be read again)
    pub running: Option<String>,
    /// (0.14.0) the records as JSON; a vector database's "find similar" box and whether the
    /// rows shown are its answer; the time range and chart
    pub json: bool, pub search: Option<Entity<InputState>>, pub searched: bool, pub time: crate::ui::dbkinds::TimeView,
    /// the "find similar" box's Enter (goes with the tab)
    pub search_sub: Option<gpui_kit::Subscription>,
}

#[derive(Clone, PartialEq, Default, Debug)]
pub enum Act { #[default] Run, /** (0.18.1) the edited connection, whose changes wait */ SaveConn(String), Quit, Disconnect(String), CloseTab(String), RunAll, /** cell edits, asked first on prod */ Submit, /** (0.14.0) a record of a database without SQL, by its key (never its row: the rows may change meanwhile) */ DeleteRec(String) }
pub struct Confirm { pub title: String, pub body: String, pub tab: String, pub sql: String, pub danger: bool, pub act: Act }

/// The Add / Edit connection popup.
pub struct ConnDlg {
    pub editing: Option<String>,
    pub name: Entity<InputState>, pub host: Entity<InputState>, pub port: Entity<InputState>, pub user: Entity<InputState>,
    pub pass: Entity<InputState>, pub database: Entity<InputState>,
    pub ssh_host: Entity<InputState>, pub ssh_user: Entity<InputState>, pub ssh_port: Entity<InputState>, pub ssh_key: Entity<InputState>, pub ssh_pass: Entity<InputState>,
    /// the engine the port and the Database hint were last set for (they follow when another engine is chosen)
    pub shown_engine: Option<Engine>,
    pub engine: Engine, pub env: Env, pub commit: Option<bool>, pub ssh: bool, pub allow: crate::core::db::config::Allow, pub global: bool, pub from_here: bool,
    /// (0.9.9) through a Tern machine (its id); "": directly or through SSH
    pub via: String,
    pub test: Option<Result<String, String>>, pub testing: bool,
    /// (0.14.0) the type picker shows (a new connection starts there; "Change" goes back), its search box, the type
    /// picked (a wire-compatible database's own id), a file's path, the embedding setting of a vector database
    pub picking: bool, pub pick_q: Entity<InputState>, pub flavor: String, pub file: Entity<InputState>,
    pub embed_url: Entity<InputState>, pub embed_model: Entity<InputState>, pub embed_key: Entity<InputState>,
}

fn key(conn: &str, db: &str) -> String { format!("{conn}\u{1}{db}") }
fn env_color(t: &Theme, e: Env) -> gpui_kit::Hsla { match e { Env::Prod => t.red, Env::Staging => t.amber, Env::Dev => t.blue, Env::Local => t.green } }

/// (0.11.3) the saved queries of each project, kept while their folder stays the same (core::memo)
static QUERIES_KEPT: crate::core::memo::Memo<Vec<(String, String)>> = crate::core::memo::Memo::new();
/// A row of the connections' list: which connection, database and table.
#[derive(Clone, Copy)]
enum DbRow { Empty, Conn(usize), /** changes waiting for Commit or Roll back */ Changes(usize), Failed(usize), Database(usize, usize), Table(usize, usize, usize) }

impl Workspace {
    /// A project's connections, then the ones shown in every project: kept on this Mac, or for a remote project on the
    /// other Mac (its own, and its global ones), plus this Mac's global ones (they connect from this Mac).
    pub fn db_conns_of(&self, p: &Project) -> Vec<DbConn> {
        match db_where(&p.root) {
            Some((mac, path)) => {
                let mut v = self.db.remote_store.get(&mac).map(|s| s.conns(&path)).unwrap_or_default();
                for g in &self.db.store.global { if !v.iter().any(|c| c.id == g.id) { let mut g = g.clone(); g.global = true; g.from_here = true; v.push(g); } }
                v
            }
            None => self.db.store.conns(&p.root),
        }
    }
    /// The active project's connections.
    pub fn db_conns(&self) -> Vec<DbConn> { match self.project() { Some(p) => self.db_conns_of(p), None => self.db.store.conns("") } }
    /// Read this Mac's store again if another window (or Tern on the other side of a link) changed it.
    pub fn db_refresh_store(&mut self) -> bool {
        if self.db.store_path.as_os_str().is_empty() { self.db.store_path = dbstore::path(); }
        let m = dbstore::modified_at(&self.db.store_path);
        if m == self.db.store_at { return false }
        self.db.store_at = m; self.db.store = dbstore::load_at(&self.db.store_path); true
    }
    /// A remote project's connections, asked from the other Mac (now and then while they are shown; `force`: now).
    pub fn db_ask_remote_store(&mut self, force: bool) {
        let Some((mac, _)) = self.project().and_then(|p| db_where(&p.root)) else { return };
        if !force && self.db.remote_asked.get(&mac).is_some_and(|t| t.elapsed() < std::time::Duration::from_secs(15)) { return }
        self.db.remote_asked.insert(mac.clone(), std::time::Instant::now());
        let root = crate::core::remote::join(&mac, "/");
        std::thread::spawn(move || { let r = crate::core::remote::call(&root, "dbstore", serde_json::json!({"op": "get"})); crate::core::remote::emit_db(format!("store\u{1}{mac}"), r); });
    }
    /// Change where the active project's connections are kept: this Mac's store, or the other Mac's (`remote`).
    pub(crate) fn db_store_edit(&mut self, remote: bool, a: Value) {
        let mac = self.project().and_then(|p| db_where(&p.root)).map(|x| x.0);
        match (remote, mac) {
            (true, Some(mac)) => {
                // shown at once; the other Mac's answer (its whole store) replaces it
                // (review 0.14.0) also before that machine's list has come (a file opened from the tree shows at once)
                { let s = self.db.remote_store.entry(mac.clone()).or_default(); let _ = dbstore::apply(s, &a); }
                let root = crate::core::remote::join(&mac, "/");
                std::thread::spawn(move || { let r = crate::core::remote::call(&root, "dbstore", a); crate::core::remote::emit_db(format!("store\u{1}{mac}"), r); });
            }
            _ => { let _ = dbstore::update_at(&self.db.store_path, |s| dbstore::apply(s, &a)); self.db_refresh_store(); }
        }
    }
    pub fn db_conn(&self, id: &str) -> Option<DbConn> { self.db_conns().into_iter().find(|c| c.id == id) }
    fn db_req(&mut self, tag: String, conn: &str, op: DbOp) {
        let Some(cfg) = self.db_conn(conn) else { return };
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        crate::core::db::ops::request(tag, root, cfg, op);
    }
    fn db_req_cfg(&mut self, tag: String, cfg: DbConn, op: DbOp) {
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        crate::core::db::ops::request(tag, root, cfg, op);
    }
    /// (0.15.0) A connection (or the dialog's Test, "test") waits for its type's set-up there: asked again in a moment,
    /// while it still waits (collapsed, refreshed or the dialog closed: not asked again).
    fn db_after_setup(&mut self, conn: String, cx: &mut Context<Self>) {
        cx.spawn(async move |w, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
            let _ = w.update(cx, |w, cx| {
                if conn == "test" { if w.db.dlg.as_ref().is_some_and(|d| d.testing) { w.db_dlg_test(cx); } }
                else if w.db.busy.contains(&conn) { w.db_req(format!("dbs\u{1}{conn}"), &conn, DbOp::Connect); }
                cx.notify();
            });
        }).detach();
    }
    /// What a tab runs on: a console its own session (its database, its commit mode), a table the connection's.
    pub fn db_tab_cfg(&self, tab: &str) -> Option<DbConn> {
        let t = self.db.tabs.iter().find(|t| t.id == tab)?;
        // (its own project's connection: that one need not be the project shown)
        let mut c = match self.saved.projects.iter().find(|p| p.id == t.project) { Some(p) => self.db_conns_of(p), None => self.db_conns() }.into_iter().find(|c| c.id == t.conn)?;
        if let TabKind::Console { db } = &t.kind { c.session = Some(format!("{}#{}", t.conn, t.id)); c.schema = Some(db.clone()); if t.auto.is_some() { c.auto_commit = t.auto; } }
        Some(c)
    }
    /// The session a tab's changes wait in (what Commit / Roll back act on).
    pub fn db_tab_key(&self, tab: &str) -> String { self.db_tab_cfg(tab).map(|c| c.key()).unwrap_or_default() }
    fn db_key_cfg(&self, key: &str) -> Option<DbConn> { match key.split_once('#') { Some((_, tab)) => self.db_tab_cfg(tab), None => self.db_conn(key) } }
    /// The tabs of the active project.
    /// The active project's database tabs this window shows ((0.12.0) not those in another window; a window holding one
    /// tab shows that tab).
    pub fn db_visible(&self) -> Vec<&DbTab> {
        let p = self.saved.active_id.clone().unwrap_or_default();
        if let Some(pc) = self.wins.cur_piece().filter(|pc| pc.kind == "db") { return self.db.tabs.iter().filter(|t| t.id == pc.id).collect() }
        self.db.tabs.iter().filter(|t| t.project == p && !self.wins.elsewhere("db", &t.id)).collect()
    }
    /// The tab shown: the active one if it is this project's, else this project's last.
    pub fn db_shown(&self) -> Option<String> { let v = self.db_visible(); self.db.active.clone().filter(|a| v.iter().any(|t| &t.id == a)).or_else(|| v.last().map(|t| t.id.clone())) }
    /// Nothing to show in the middle: no tab of this project, or the tabs hidden.
    pub fn db_mid_empty(&self) -> bool { self.db.hide_tabs || self.db_visible().is_empty() }
    /// ⌘F here: the console's own search, a table's filter, else the tables' search.
    pub(crate) fn db_find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = if self.db_mid_empty() { None } else { self.db_shown().and_then(|id| self.db.tabs.iter().find(|t| t.id == id)) };
        match tab.map(|t| (t.editor.clone(), t.filter.clone())) {
            Some((Some(e), _)) => { e.update(cx, |s, cx| s.focus(window, cx)); window.dispatch_action(Box::new(gpui_component::input::Search), cx); }
            Some((_, Some(f))) => f.update(cx, |s, cx| s.focus(window, cx)),
            _ => if let Some(s) = self.db.search.clone() { s.update(cx, |s, cx| s.focus(window, cx)) },
        }
    }
    pub fn open_db(&mut self, cx: &mut Context<Self>) { self.center = crate::ui::shell::Center::Database; cx.notify(); }
    /// (0.11.1) Connections the project names elsewhere that are not here yet (local projects; read when asked, cheap).
    fn db_found_list(&self) -> Vec<(String, DbConn)> {
        let Some(p) = self.project().filter(|p| !crate::core::remote::is_remote(&p.root)) else { return vec![] };
        let have = self.db_conns();
        crate::core::db::found::found_cached(&p.root).into_iter().filter(|(_, c)| !have.iter().any(|h| h.host == c.host && h.port == c.port && h.database == c.database && h.user == c.user)).collect()
    }
    fn db_found_new(&self) -> Option<usize> { let n = self.db_found_list().len(); (n > 0).then_some(n) }
    /// Bring them in, in this project (each with its source in the name's place it came from); their passwords are typed
    /// once, in each one's ⋯ (Keychain).
    pub fn db_import(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let list = self.db_found_list();
        let n = list.len();
        for (_, c) in list { self.db_store_edit(false, serde_json::json!({"op": "put", "conn": c, "folder": root.clone()})); }
        self.persist();
        self.flash(&format!("Imported {n} connection{}: type each one's password once (⋯)", if n == 1 { "" } else { "s" }), cx);
        cx.notify();
    }

    pub fn db_toggle_conn_pub(&mut self, id: &str, cx: &mut Context<Self>) { self.db_toggle_conn(id, cx) }
    fn db_toggle_conn(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.db.expanded.remove(id) { self.redraw(VIEW, cx); return }
        self.db.expanded.insert(id.to_string());
        if !matches!(self.db.databases.get(id), Some(Ok(_))) { self.db.busy.insert(id.to_string()); self.db_req(format!("dbs\u{1}{id}"), id, DbOp::Connect); }
        self.redraw(VIEW, cx);
    }
    fn db_toggle_db(&mut self, conn: &str, db: &str, cx: &mut Context<Self>) {
        let k = key(conn, db);
        if self.db.expanded.remove(&k) { self.redraw(VIEW, cx); return }
        self.db.expanded.insert(k.clone());
        if !self.db.tables.contains_key(&k) { self.db_req(format!("tables\u{1}{conn}\u{1}{db}"), conn, DbOp::Tables { db: db.into() }); }
        self.redraw(VIEW, cx);
    }
    fn db_new_tab(&mut self, conn: &str, title: String, kind: TabKind, window: &mut Window, cx: &mut Context<Self>) -> String {
        let id = format!("dbt{}", crate::core::store::uid());
        let (filter, editor) = match &kind {
            TabKind::Table { .. } => { let ph = filter_hint(self.db_conn(conn).map(|c| c.engine).unwrap_or_default()); (Some(cx.new(|cx| InputState::new(window, cx).placeholder(ph))), None) }
            TabKind::Console { .. } => (None, Some(cx.new(|cx| EditorState::new(window, cx).language("sql").default_value("")))),
        };
        let project = self.saved.active_id.clone().unwrap_or_default();
        self.db.hide_tabs = false;
        self.db.tabs.push(DbTab { id: id.clone(), project, conn: conn.into(), auto: None, title, kind, rows: None, loading: false, total: None, offset: 0, order: None, filter, editor, edits: BTreeMap::new(), sel: None, editing: None, describe: None, view: "data", msg: None, running: None, json: false, search: None, searched: false, time: Default::default(), search_sub: None });
        if let Some(ed) = self.db.tabs.last().and_then(|t| t.editor.clone()) { self.db_attach_completion(&id, &ed, cx); }
        self.db.active = Some(id.clone());
        self.center = crate::ui::shell::Center::Database;
        id
    }
    /// Open a table (or view): its first page and its row count.
    pub fn db_open_table(&mut self, conn: &str, db: &str, table: &str, filter: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.db_new_tab(conn, table_label(table), TabKind::Table { db: db.into(), table: table.into() }, window, cx);
        if let (Some(f), Some(tab)) = (filter, self.db.tabs.iter().find(|t| t.id == id)) { if let Some(inp) = tab.filter.clone() { inp.update(cx, |s, cx| s.set_value(f, window, cx)); } }
        self.db_reload(&id, cx);
    }
    pub fn db_open_console(&mut self, conn: &str, db: &str, sql: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> String {
        let n = (1..).find(|n| !self.db_visible().iter().any(|t| t.title == format!("Console {n}"))).unwrap_or(1);
        let id = self.db_new_tab(conn, format!("Console {n}"), TabKind::Console { db: db.into() }, window, cx);
        if let Some(sql) = sql { if let Some(ed) = self.db.tabs.iter().find(|t| t.id == id).and_then(|t| t.editor.clone()) { ed.update(cx, |s, cx| s.set_value(sql, window, cx)); } }
        self.redraw(VIEW, cx);
        id
    }
    pub fn db_reload_pub(&mut self, tab: &str, cx: &mut Context<Self>) { self.db_reload(tab, cx) }
    pub fn db_req_pub(&mut self, tag: String, conn: &str, op: DbOp) { self.db_req(tag, conn, op) }
    pub fn db_grid_pub(&mut self, t: &Theme, tab: &str, editable: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement { self.db_grid(t, tab, editable, window, cx) }
    fn db_reload(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) else { return };
        let TabKind::Table { db, table } = &t.kind else { return };
        let typed = t.filter.as_ref().map(|f| f.read(cx).value().to_string()).unwrap_or_default();
        let (db, table, order, offset, conn) = (db.clone(), table.clone(), t.order.clone(), t.offset, t.conn.clone());
        t.loading = true; t.edits.clear(); t.editing = None; t.msg = None; t.searched = false;
        // (0.14.0) the time range, in the database's words, before the filter typed
        let filter = match self.db_range_filter(tab) { Some(r) if typed.trim().is_empty() => r, Some(r) => format!("{r} AND ({typed})"), None => typed };
        self.db_req(format!("page\u{1}{tab}"), &conn, DbOp::Page { db: db.clone(), table: table.clone(), filter: filter.clone(), order, offset, limit: PAGE });
        self.db_req(format!("count\u{1}{tab}"), &conn, DbOp::Count { db, table, filter });
        self.redraw(VIEW, cx);
    }

    /// Run what is under the cursor (or the selection) in a console; risky statements are asked about first.
    pub fn db_run(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(t) = self.db.tabs.iter().find(|t| t.id == tab) else { return };
        let Some(ed) = t.editor.clone() else { return };
        let (text, sel) = { let s = ed.read(cx); (s.value().to_string(), s.selected_range()) };
        let engine = self.db_conn(&t.conn).map(|c| c.engine).unwrap_or_default();
        let sql = if sel.end > sel.start && sel.end <= text.len() { text[sel.start..sel.end].trim().to_string() } else { safety::statement_at_for(engine, &text, ed.read(cx).cursor()) };
        if sql.is_empty() { return }
        let conn = t.conn.clone();
        self.db_ask_then_run(tab, &conn, sql, cx);
    }
    /// Run the whole console, statement by statement (stops at the first error); asked first when one of them is risky.
    pub fn db_run_all(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(ed) = self.db.tabs.iter().find(|t| t.id == tab).and_then(|t| t.editor.clone()) else { return };
        let Some(cfg) = self.db_tab_cfg(tab) else { return };
        let list: Vec<String> = safety::split_for(cfg.engine, &ed.read(cx).value()).into_iter().map(|s| s.text).filter(|s| !s.trim().is_empty()).collect();
        if list.is_empty() { return }
        let risky: Vec<String> = list.iter().filter(|q| { let st = safety::classify_for(cfg.engine, q); st.no_where || st.kind == Kind::Schema || (cfg.env == Env::Prod && st.kind == Kind::Write) }).map(|q| q.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(90).collect()).collect();
        self.db.queue.insert(tab.to_string(), list.iter().rev().cloned().collect());
        if risky.is_empty() { self.db_next_in_queue(tab, cx); return }
        self.db.confirm = Some(Confirm { title: format!("Run {} statements", list.len()), body: format!("{} of them change{} a lot or can't be rolled back:\n{}", risky.len(), if risky.len() == 1 { "s" } else { "" }, risky.join("\n")), tab: tab.into(), sql: String::new(), danger: true, act: Act::RunAll });
        self.redraw(VIEW, cx);
    }
    fn db_next_in_queue(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(next) = self.db.queue.get_mut(tab).and_then(|q| q.pop()) else { self.db.queue.remove(tab); return };
        if self.db.queue.get(tab).is_some_and(|q| q.is_empty()) { self.db.queue.remove(tab); }
        let conn = self.db.tabs.iter().find(|t| t.id == tab).map(|t| t.conn.clone()).unwrap_or_default();
        self.db_exec(tab, &conn, next, cx);
    }
    fn db_ask_then_run(&mut self, tab: &str, conn: &str, sql: String, cx: &mut Context<Self>) {
        let Some(cfg) = self.db_tab_cfg(tab).or_else(|| self.db_conn(conn)) else { return };
        let st = safety::classify_for(cfg.engine, &sql);
        let pending = self.db.tx.get(&cfg.key()).map(|x| x.1).unwrap_or(0);
        let manual = !cfg.auto_commit();
        let q = if st.no_where {
            // how many rows: counted first, then asked (DbUi "touched")
            self.db_req_cfg(format!("touched\u{1}{tab}\u{1}{}", sql.len()), cfg.clone(), DbOp::RowsTouched { sql: sql.clone() });
            Some(Confirm { title: format!("{} without WHERE", st.verb), body: "This changes every row of the table. Counting the rows…".into(), tab: tab.into(), sql: sql.clone(), danger: true, act: Act::Run })
        } else if st.kind == Kind::Schema && cfg.engine.ddl_commits() && (manual || cfg.env == Env::Prod) {
            Some(Confirm { title: format!("{} is saved at once", st.verb), body: format!("{} saves schema changes immediately: they can't be rolled back{}.", cfg.engine.label(), if pending > 0 { format!(", and it also commits your {pending} waiting change{}", if pending == 1 { "" } else { "s" }) } else { String::new() }), tab: tab.into(), sql: sql.clone(), danger: true, act: Act::Run })
        } else if cfg.env == Env::Prod && matches!(st.kind, Kind::Write | Kind::Schema) {
            Some(Confirm { title: "A production database".into(), body: format!("This {} changes data on {} (prod).{}", st.verb, cfg.name, if manual { " It waits in a transaction until you Commit." } else { "" }), tab: tab.into(), sql: sql.clone(), danger: true, act: Act::Run })
        } else { None };
        match q { Some(c) => { self.db.confirm = Some(c); self.redraw(VIEW, cx); } None => self.db_exec(tab, conn, sql, cx) }
    }
    fn db_exec(&mut self, tab: &str, conn: &str, sql: String, cx: &mut Context<Self>) {
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) { t.loading = true; t.msg = None; t.running = Some(sql.clone()); }
        self.db.show_history.remove(tab);
        self.db.history.insert(0, (conn.to_string(), sql.clone(), true, 0)); self.db.history.truncate(200);
        match self.db_tab_cfg(tab) { Some(cfg) => self.db_req_cfg(format!("run\u{1}{tab}"), cfg, DbOp::Run { sql, limit: PAGE }), None => self.db_req(format!("run\u{1}{tab}"), conn, DbOp::Run { sql, limit: PAGE }) }
        self.redraw(VIEW, cx);
    }
    /// (review 0.14.0) A read Claude asked to show: Claude's guarded read (each database's own read-only rules).
    fn db_exec_read(&mut self, tab: &str, sql: String, cx: &mut Context<Self>) {
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) { t.loading = true; t.msg = None; t.running = None; }
        if let Some(cfg) = self.db_tab_cfg(tab) { self.db_req_cfg(format!("run\u{1}{tab}"), cfg, DbOp::Read { sql, limit: PAGE }); }
        self.redraw(VIEW, cx);
    }
    /// Changes waiting for Commit, on every connection.
    pub fn db_pending(&self) -> u32 { self.db.tx.values().map(|x| x.1).sum() }
    /// ⌘Q: with changes not committed, asked first (they are rolled back).
    pub fn quit_or_ask(&mut self, cx: &mut Context<Self>) {
        // ⌘Q while Claude works: the same question as the red button (it says what stops)
        let working = self.saved.projects.iter().any(|p| p.sessions.iter().any(|s| s.convo.status == crate::core::session::Status::Working));
        if working && !self.db.quit_ok { self.ask_quit(cx); return }
        // saves not yet written on another machine: the same question (they are lost otherwise)
        if self.remote_unsaved(cx) > 0 && !self.db.quit_ok { self.ask_quit(cx); return }
        // (0.18.1) files of this device that could not be saved (a full disk), or not saved with Auto-save off
        if !self.db.quit_ok && self.save_before_quit(cx) { self.ask_quit(cx); return }
        // (0.11.0) a codespace running: said the first time only (it keeps running after Tern quits)
        if !self.saved.settings.cs_quit_told && !self.db.quit_ok && !self.running_codespaces().is_empty() { self.saved.settings.cs_quit_told = true; self.persist(); self.ask_quit(cx); return }
        let n = self.db_pending();
        if n == 0 || self.db.quit_ok { cx.quit(); return }
        self.center = crate::ui::shell::Center::Database;
        self.db.confirm = Some(Confirm { title: format!("{n} change{} not committed", if n == 1 { "" } else { "s" }), body: "Quitting rolls them back. Commit them first to keep them.".into(), tab: String::new(), sql: String::new(), danger: true, act: Act::Quit });
        cx.notify();
    }
    fn db_ask_disconnect(&mut self, conn: &str, cx: &mut Context<Self>) {
        let n: u32 = self.db.tx.iter().filter(|(k, _)| *k == conn || k.starts_with(&format!("{conn}#"))).map(|(_, v)| v.1).sum();
        if n == 0 { self.db_disconnect(conn, cx); return }
        self.db.confirm = Some(Confirm { title: format!("{n} change{} not committed", if n == 1 { "" } else { "s" }), body: "Disconnecting rolls them back. Commit them first to keep them.".into(), tab: String::new(), sql: String::new(), danger: true, act: Act::Disconnect(conn.into()) });
        self.redraw(VIEW, cx);
    }
    pub fn db_disconnect(&mut self, conn: &str, cx: &mut Context<Self>) {
        self.db_sessions_end(conn, format!("disc\u{1}{conn}")); self.db.databases.remove(conn); self.db.expanded.remove(conn);
        self.db.expanded.retain(|k| !k.starts_with(&format!("{conn}\u{1}"))); self.db.tables.retain(|k, _| !k.starts_with(&format!("{conn}\u{1}")));
        self.flash("Disconnected", cx); self.redraw(VIEW, cx);
    }
    /// Every open session of a connection ends: its own and each console's.
    fn db_sessions_end(&mut self, conn: &str, tag: String) {
        self.db_req(tag, conn, DbOp::Disconnect);
        let consoles: Vec<String> = self.db.tabs.iter().filter(|t| t.conn == conn && matches!(t.kind, TabKind::Console { .. })).map(|t| t.id.clone()).collect();
        for t in consoles { if let Some(c) = self.db_tab_cfg(&t) { self.db_req_cfg("disc".into(), c, DbOp::Disconnect); } }
        self.db.tx.retain(|k, _| k != conn && !k.starts_with(&format!("{conn}#")));
    }
    /// Saved queries: `.tern/queries/*.sql` in the project (kept with it, in git if you like).
    pub fn db_saved_queries(&self) -> Vec<(String, String)> {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return vec![] };
        if crate::core::remote::is_remote(&root) { return vec![] }
        // (0.11.3) the panel draws from it on every frame: kept while the folder stays the same (core::memo)
        let dir = std::path::Path::new(&root).join(".tern/queries");
        QUERIES_KEPT.get(&root, crate::core::memo::FILES_TTL, &crate::core::memo::stamp(&[&dir]), || {
        let mut v: Vec<(String, String)> = std::fs::read_dir(std::path::Path::new(&root).join(".tern/queries")).into_iter().flatten().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "sql")).map(|e| (e.path().file_stem().unwrap_or_default().to_string_lossy().to_string(), e.path().to_string_lossy().to_string())).collect();
        v.sort(); v })
    }
    fn db_save_query(&mut self, tab: &str, name: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(ed) = self.db.tabs.iter().find(|t| t.id == tab).and_then(|t| t.editor.clone()) else { return };
        let slug: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>().trim_matches('-').to_string();
        if slug.is_empty() { return }
        let path = format!("{root}/.tern/queries/{slug}.sql");
        QUERIES_KEPT.forget(&root);
        match crate::core::fsx::write_own(&root, &format!(".tern/queries/{slug}.sql"), &ed.read(cx).value()) { Ok(()) => { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) { t.title = slug.clone(); } self.flash(&format!("Saved as .tern/queries/{slug}.sql"), cx) } Err(e) => self.flash(&e, cx) }
        self.db.saving = None; self.redraw(VIEW, cx);
    }
    fn db_open_saved(&mut self, name: &str, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let sql = std::fs::read_to_string(path).unwrap_or_default();
        // the connection of the tab you are in, else the first
        let conn = self.db.active.as_ref().and_then(|a| self.db.tabs.iter().find(|t| &t.id == a)).map(|t| t.conn.clone()).or_else(|| self.db_conns().first().map(|c| c.id.clone()));
        let Some(conn) = conn else { self.flash("Add a connection first", cx); return };
        let db = self.db_conn(&conn).map(|c| c.default_db()).unwrap_or_default();
        let id = self.db_open_console(&conn, &db, Some(sql), window, cx);
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == id) { t.title = name.to_string(); }
    }
    /// Commit or roll back what waits in a session (a connection's, or a console's own `conn#tab`).
    fn db_commit(&mut self, key: &str, keep: bool, cx: &mut Context<Self>) { if let Some(c) = self.db_key_cfg(key) { self.db_req_cfg(format!("commit\u{1}{key}"), c, DbOp::Commit { keep }); } self.redraw(VIEW, cx); }
    fn db_cancel(&mut self, key: &str, cx: &mut Context<Self>) { if let Some(c) = self.db_key_cfg(key) { self.db_req_cfg(format!("cancel\u{1}{key}"), c, DbOp::Cancel); } self.db.queue.clear(); self.flash("Stopping…", cx); }
    /// Close a tab: a console with changes not committed is asked about first; its own session is closed.
    pub fn db_close_tab(&mut self, tab: &str, ask: bool, cx: &mut Context<Self>) {
        let key = self.db_tab_key(tab);
        let console = self.db.tabs.iter().any(|t| t.id == tab && matches!(t.kind, TabKind::Console { .. }));
        let n = if console { self.db.tx.get(&key).map(|x| x.1).unwrap_or(0) } else { 0 };
        if ask && n > 0 { self.db.confirm = Some(Confirm { title: format!("{n} change{} not committed", if n == 1 { "" } else { "s" }), body: "Closing this console rolls them back. Commit them first to keep them.".into(), tab: tab.into(), sql: String::new(), danger: true, act: Act::CloseTab(tab.into()) }); self.redraw(VIEW, cx); return }
        if console { if let Some(c) = self.db_tab_cfg(tab) { self.db_req_cfg("disc".into(), c, DbOp::Disconnect); } self.db.tx.remove(&key); }
        self.db.tabs.retain(|t| t.id != tab); self.db.queue.remove(tab);
        if self.db.active.as_deref() == Some(tab) { self.db.active = self.db_visible().last().map(|t| t.id.clone()); }
        self.redraw(VIEW, cx);
    }
    /// (0.18.1) The connections (not a console's own) a project worked on that no other open project has: they end with it.
    /// With what names one: its table's tab, else the connection.
    pub fn db_of_project(&self, id: &str) -> Vec<(String, DbConn)> {
        let Some(p) = self.saved.projects.iter().find(|p| p.id == id) else { return vec![] };
        // (a connection's session is where it runs: this device, or the project's machine)
        let place = |p: &Project, c: &DbConn| (c.id.clone(), db_where(&p.root).map(|x| x.0).filter(|_| crate::core::db::ops::runs_remote(&p.root, c)));
        let others: HashSet<(String, Option<String>)> = self.saved.projects.iter().filter(|q| q.id != id).flat_map(|q| self.db_conns_of(q).into_iter().map(move |c| place(q, &c))).collect();
        self.db_conns_of(p).into_iter().filter(|c| !others.contains(&place(p, c))).filter_map(|c| {
            let tab = self.db.tabs.iter().find(|t| t.project == id && t.conn == c.id && matches!(t.kind, TabKind::Table { .. }));
            if tab.is_none() && !self.db.tx.contains_key(&c.id) { return None }
            Some((tab.map(|t| t.title.clone()).unwrap_or(c.name.clone()), c))
        }).collect()
    }
    /// Let go of a connection: what is not committed on it is rolled back, its locks end.
    pub fn db_let_go(&mut self, c: DbConn) { self.db.tx.remove(&c.key()); self.db_req_cfg("disc".into(), c, DbOp::Disconnect); }
    /// A console runs on another connection or database, or changes its commit mode. Its session starts again, so
    /// changes not committed must be committed or rolled back first.
    fn db_retarget(&mut self, tab: &str, conn: Option<String>, db: Option<String>, auto: Option<Option<bool>>, cx: &mut Context<Self>) {
        let key = self.db_tab_key(tab);
        if self.db.tx.get(&key).is_some_and(|x| x.1 > 0) { self.flash("Commit or roll back this console's changes first", cx); self.db.picker = None; self.redraw(VIEW, cx); return }
        if let Some(c) = self.db_tab_cfg(tab) { self.db_req_cfg("disc".into(), c, DbOp::Disconnect); }
        self.db.tx.remove(&key);
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) {
            if let Some(c) = conn { t.conn = c; }
            if let (Some(d), TabKind::Console { db: cur }) = (db, &mut t.kind) { *cur = d; }
            if let Some(a) = auto { t.auto = a; }
        }
        self.db.picker = None; self.persist(); self.redraw(VIEW, cx);
    }

    /// Submit the cell edits of a table tab: one UPDATE per row, by its primary key.
    fn db_submit_edits(&mut self, tab: &str, cx: &mut Context<Self>) { self.db_submit_edits_ok(tab, false, cx) }
    pub(crate) fn db_submit_edits_ok(&mut self, tab: &str, asked: bool, cx: &mut Context<Self>) {
        // a production database: asked first, as for a statement you run
        if !asked { if let Some(cfg) = self.db_tab_cfg(tab).filter(|c| c.env == Env::Prod) {
            let n = self.db.tabs.iter().find(|t| t.id == tab).map(|t| t.edits.keys().map(|k| k.0).collect::<std::collections::BTreeSet<_>>().len()).unwrap_or(0);
            self.db.confirm = Some(Confirm { title: "A production database".into(), body: format!("Save {n} edited row{} on {} (prod)?{}", if n == 1 { "" } else { "s" }, cfg.name, if !cfg.auto_commit() { " They wait in a transaction until you Commit." } else { "" }), tab: tab.into(), sql: String::new(), danger: true, act: Act::Submit });
            self.redraw(VIEW, cx); return
        } }
        // (0.14.0) a database without SQL: each edited row is a change of its record
        if self.db.tabs.iter().find(|t| t.id == tab).and_then(|t| self.db_conn(&t.conn)).is_some_and(|c| !c.engine.sql()) { self.db_submit_records(tab, cx); return }
        let Some(t) = self.db.tabs.iter().find(|t| t.id == tab) else { return };
        let TabKind::Table { db, table } = &t.kind else { return };
        let Some(Ok(rows)) = &t.rows else { return };
        let pk: Vec<String> = t.describe.as_ref().map(|d| d.columns.iter().filter(|c| c.key == "PRI").map(|c| c.name.clone()).collect()).unwrap_or_default();
        if pk.is_empty() { self.flash("This table has no primary key: edit it with an UPDATE in a console", cx); return }
        let engine = self.db_conn(&t.conn).map(|c| c.engine).unwrap_or_default();
        let q = |n: &str| crate::core::db::driver::quote(engine, n);
        let lit = |v: &Option<String>| match v { None => "NULL".to_string(), Some(s) => crate::core::db::driver::literal(engine, s) };
        let mut by_row: BTreeMap<usize, Vec<(usize, Option<String>)>> = BTreeMap::new();
        for ((r, c), v) in &t.edits { by_row.entry(*r).or_default().push((*c, v.clone())); }
        let mut stmts = vec![];
        for (r, cells) in by_row {
            let Some(row) = rows.rows.get(r) else { continue };
            let set = cells.iter().map(|(c, v)| format!("{} = {}", q(&rows.cols[*c].name), lit(v))).collect::<Vec<_>>().join(", ");
            let wh = pk.iter().map(|k| { let i = rows.cols.iter().position(|c| &c.name == k).unwrap_or(0); match &row[i] { Some(v) => format!("{} = {}", q(k), lit(&Some(v.clone()))), None => format!("{} IS NULL", q(k)) } }).collect::<Vec<_>>().join(" AND ");
            stmts.push(format!("UPDATE {}.{} SET {set} WHERE {wh}", q(db), q(table)));
        }
        let conn = t.conn.clone();
        let n = stmts.len();
        for (i, s) in stmts.into_iter().enumerate() { self.db_req(format!("edit\u{1}{tab}\u{1}{}", if i + 1 == n { "last" } else { "" }), &conn, DbOp::Run { sql: s, limit: 1 }); }
    }

    /// An answer from a database request.
    pub fn on_db(&mut self, tag: String, r: Result<Value, String>, window: &mut Window, cx: &mut Context<Self>) {
        let parts: Vec<&str> = tag.split('\u{1}').collect();
        // the Docker view's and the web panel's answers come the same way
        if parts.first() == Some(&"dk") { self.on_docker(&parts[1..], r, cx); return }
        // files changed outside Tern (the watcher): read them in a moment, in one batch
        if parts.first() == Some(&"fs") { self.fs_wake(cx); return }
        // Tern's tools for Claude come the way the web panel's do (web/req/<n>)
        // a click in a web page: it has the keyboard now, so Tern's own text boxes let go (⌘A, ⌘C… act in the page)
        if let (["web", "console", _], Ok(v)) = (parts.as_slice(), &r) { if v["k"] == "focus" { window.blur(cx); return } }
        if let (["web", "req", n], Ok(v)) = (parts.as_slice(), &r) { if v["tool"].as_str().is_some_and(|t| t.starts_with("tern_")) { if let Ok(n) = n.parse() { self.tern_request(n, v.clone(), window, cx); } return } if let Ok(n) = n.parse() { self.web_request(n, v.clone(), window, cx); } return }
        if parts.first() == Some(&"web") { self.on_web(&parts[1..], r, cx); return }
        if let ["termdrop", id] = parts[..] { self.on_term_drop(id, r, cx); return }
        if parts.first() == Some(&"attach") { self.on_attach(&parts[1..], r, cx); return }
        if parts.first() == Some(&"files") { self.on_files(&parts[1..], r, cx); return }
        // (0.14.0) completion's names
        if parts.first().is_some_and(|p| matches!(*p, "acdbs" | "actables" | "accols" | "acrout")) { self.db_on_complete_load(&parts, r); return }
        match parts.as_slice() {
            // (0.15.0) its type is being set up there first: the step shows on the connection, and Connect is asked again
            ["dbs", conn] if r.as_ref().is_ok_and(|v| v.get("setup").is_some()) => { let step = r.as_ref().ok().and_then(|v| v["setup"]["step"].as_str()).unwrap_or("").to_string(); self.db.setup.insert(conn.to_string(), step); self.db_after_setup(conn.to_string(), cx); }
            ["dbs", conn] => { self.db.busy.remove(*conn); self.db.setup.remove(*conn); self.db.databases.insert(conn.to_string(), r.map(|v| v["databases"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()));
                // one database set on the connection: open it
                if let (Some(c), Some(Ok(list))) = (self.db_conn(conn), self.db.databases.get(*conn).cloned()) { let def = c.default_db(); let only = if !def.is_empty() && list.contains(&def) { Some(def) } else if list.len() == 1 { Some(list[0].clone()) } else { None }; if let Some(d) = only { if !self.db.expanded.contains(&key(conn, &d)) { self.db_toggle_db(conn, &d, cx); } } } }
            ["tables", conn, db] => { if let Ok(v) = r { if let Ok(t) = serde_json::from_value::<Vec<TableInfo>>(v) { self.db.tables.insert(key(conn, db), t); } } else if let Err(e) = r { self.flash(&e, cx); } }
            ["page", tab] => { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) { t.loading = false; t.rows = Some(r.and_then(|v| serde_json::from_value::<Rows>(v).map_err(|e| e.to_string())));
                if t.describe.is_none() { if let TabKind::Table { db, table } = &t.kind { let (c, d, tb) = (t.conn.clone(), db.clone(), table.clone()); self.db_req(format!("desc\u{1}{tab}"), &c, DbOp::Describe { db: d, table: tb }); } } } }
            ["count", tab] => { if let (Some(t), Ok(v)) = (self.db.tabs.iter_mut().find(|t| t.id == *tab), r) { t.total = v.as_u64(); } }
            // (0.14.0) a similarity search's answer; a record saved or deleted
            ["search", tab] => { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) { t.loading = false; match r.and_then(|v| serde_json::from_value::<Rows>(v).map_err(|e| e.to_string())) { Ok(rows) => { t.msg = Some((format!("{} similar record{} · {} ms", rows.rows.len(), if rows.rows.len() == 1 { "" } else { "s" }, rows.ms), false)); t.rows = Some(Ok(rows)); } Err(e) => { t.msg = Some((e, true)); t.searched = false; } } } }
            ["rec", tab] => { match r { Err(e) => self.flash(&format!("Not saved: {e}"), cx),
                Ok(v) => { let note = v["rows"]["note"].as_str().unwrap_or("").to_string(); if let (Some(o), Some(p)) = (v["tx"]["open"].as_bool(), v["tx"]["pending"].as_u64()) { if let Some(c) = self.db.tabs.iter().find(|t| t.id == *tab).map(|t| t.conn.clone()) { self.db.tx.insert(c, (o, p as u32)); } }
                    self.flash(if note.is_empty() { "Saved" } else { "Waits for Commit" }, cx); self.db_reload(tab, cx); } } }
            ["desc", tab] => { if let (Some(t), Ok(v)) = (self.db.tabs.iter_mut().find(|t| t.id == *tab), r) { t.describe = serde_json::from_value(v).ok(); } }
            ["run", tab] => {
                let key = self.db_tab_key(tab);
                let mut conn = None; let mut failed = false; let mut ddl = false;
                let eng = self.db.tabs.iter().find(|t| t.id == *tab).and_then(|t| self.db_conn(&t.conn)).map(|c| c.engine).unwrap_or_default();
                if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) {
                    t.loading = false; conn = Some(t.conn.clone());
                    ddl = r.is_ok() && t.running.take().is_some_and(|s| safety::classify_for(eng, &s).kind == Kind::Schema);
                    match r {
                        Ok(v) => { let rows: Option<Rows> = serde_json::from_value(v["rows"].clone()).ok().or_else(|| v.get("cols").and_then(|_| serde_json::from_value(v.clone()).ok()));
                            if let Some(rw) = &rows { t.msg = Some((if rw.cols.is_empty() { format!("{} row{} changed · {} ms", rw.affected, if rw.affected == 1 { "" } else { "s" }, rw.ms) } else { format!("{}{} row{} · {} ms", rw.rows.len(), if rw.more { "+" } else { "" }, if rw.rows.len() == 1 { "" } else { "s" }, rw.ms) }, false)); }
                            if rows.as_ref().is_some_and(|x| !x.cols.is_empty()) { t.rows = rows.map(Ok); }
                            if let (Some(o), Some(p)) = (v["tx"]["open"].as_bool(), v["tx"]["pending"].as_u64()) { self.db.tx.insert(key.clone(), (o, p as u32)); } }
                        Err(e) => { failed = true; t.msg = Some((e, true)); if let Some(h) = self.db.history.first_mut() { h.2 = false; } }
                    }
                }
                // (0.14.0) a schema change: the tree and completion read the names again
                if let Some(c) = conn.filter(|_| ddl) { self.db_forget_names(&c); self.db_refresh(&c, cx); }
                // Run all: the next statement, unless this one failed
                if failed { if let Some(q) = self.db.queue.remove(*tab) { if !q.is_empty() { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) { if let Some(m) = t.msg.as_mut() { m.0 = format!("{} ({} statement{} not run)", m.0, q.len(), if q.len() == 1 { "" } else { "s" }); } } } } }
                else if self.db.queue.contains_key(*tab) { self.db_next_in_queue(tab, cx); }
            }
            ["edit", tab, last] => {
                match r { Err(e) => { self.flash(&format!("Not saved: {e}"), cx); }
                    Ok(v) => if let (Some(o), Some(p)) = (v["tx"]["open"].as_bool(), v["tx"]["pending"].as_u64()) { if let Some(c) = self.db.tabs.iter().find(|t| t.id == *tab).map(|t| t.conn.clone()) { self.db.tx.insert(c, (o, p as u32)); } } }
                if *last == "last" { self.db_reload(tab, cx); self.flash("Changes submitted", cx); }
            }
            ["commit", conn] => { match r { Ok(v) => { let o = v["tx"]["open"].as_bool().unwrap_or(false); self.db.tx.insert(conn.to_string(), (o, 0)); self.flash("Done", cx); if let Some(c) = self.db.save_after.clone().filter(|c| self.db_waits(c).is_empty()) { if self.db.dlg.as_ref().is_some_and(|d| d.editing.as_ref() == Some(&c)) { self.db_dlg_save(cx); } } } Err(e) => { self.db.save_after = None; self.flash(&e, cx) } }
                let tabs: Vec<String> = self.db.tabs.iter().filter(|t| t.conn == *conn && matches!(t.kind, TabKind::Table { .. })).map(|t| t.id.clone()).collect(); for t in tabs { self.db_reload(&t, cx); } }
            ["touched", tab, _] => { if let Some(c) = self.db.confirm.as_mut().filter(|c| c.tab == *tab) { c.body = match r.ok().and_then(|v| v.as_u64()) { Some(n) => format!("This changes every row of the table: {n} row{}.", if n == 1 { "" } else { "s" }), None => "This changes every row of the table.".into() }; } }
            ["test"] if r.as_ref().is_ok_and(|v| v.get("setup").is_some()) => { let step = r.as_ref().ok().and_then(|v| v["setup"]["step"].as_str()).unwrap_or("").to_string(); self.db.setup.insert("test".into(), step); self.db_after_setup("test".into(), cx); }
            ["test"] => { self.db.setup.remove("test"); if let Some(d) = self.db.dlg.as_mut() { d.testing = false; d.test = Some(r.map(|v| { let n = v["databases"].as_array().map(|a| a.len()).unwrap_or(0); format!("Connected · {n} database{}", if n == 1 { "" } else { "s" }) })); } }
            ["explain", tab] => { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) { t.msg = Some(match r { Ok(v) => (plan_summary(v.as_str().unwrap_or("")), false), Err(e) => (e, true) }); } }
            ["txs", conn] => { if let Ok(v) = r { match v["by"].as_str() { Some(b) => { self.db.tx_by.insert(conn.to_string(), b.to_string()); } None => { self.db.tx_by.remove(*conn); } } if let (Some(o), Some(p)) = (v["tx"]["open"].as_bool(), v["tx"]["pending"].as_u64()) { self.db.tx.insert(conn.to_string(), (o, p as u32)); if p > 0 { self.flash(&format!("Claude changed data: {p} change{} wait for your Commit (Databases, under the connection)", if p == 1 { "" } else { "s" }), cx); } } } }
            // a remote project's connections, from the other Mac
            ["store", mac] => { if let Ok(s) = r.and_then(|v| serde_json::from_value::<DbStore>(v).map_err(|e| e.to_string())) { self.db.remote_store.insert(mac.to_string(), s); } }
            ["cancel", _] => {}
            _ => {}
        }
        let _ = window;
        self.redraw(VIEW.and(CLAUDE), cx);
    }

    /// After Claude's database tools: db_show opens the table or query in the Database view; after db_execute, what waits for
    /// Commit on that connection is asked (the Commit / Roll back bar shows).
    pub fn db_after_claude(&mut self, name: &str, input: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let key = input["connection"].as_str().unwrap_or("");
        let conns = self.db_conns();
        let Some(c) = conns.iter().find(|c| c.id == key).or_else(|| conns.iter().find(|c| c.name.eq_ignore_ascii_case(key))).or_else(|| (conns.len() == 1).then(|| &conns[0])).cloned() else { return };
        if name.ends_with("db_execute") {
            self.db_req(format!("txs\u{1}{}", c.id), &c.id, DbOp::TxState);
            // (0.14.0) Claude changed the schema: the names are read again
            if input["sql"].as_str().is_some_and(|s| safety::classify_for(c.engine, s).kind == Kind::Schema) { self.db_forget_names(&c.id); self.db_refresh(&c.id, cx); }
            return
        }
        let db = input["database"].as_str().map(str::to_string).filter(|s| !s.is_empty()).unwrap_or(c.default_db());
        if let Some(sql) = input["sql"].as_str().filter(|s| !s.trim().is_empty()) {
            let tab = self.db_open_console(&c.id, &db, Some(sql.to_string()), window, cx);
            if let (Some(t), Some(title)) = (self.db.tabs.iter_mut().find(|t| t.id == tab), input["title"].as_str()) { t.title = title.chars().take(40).collect(); }
            // (review 0.14.0) Claude's query is shown through the guarded read (read-only, its own session), never run
            // with the console's full rights
            self.db_exec_read(&tab, sql.to_string(), cx);
        } else if let Some(table) = input["table"].as_str() {
            self.db_open_table(&c.id, &db, table, input["filter"].as_str().map(str::to_string).filter(|f| !f.is_empty()), window, cx);
        }
        self.flash("Claude showed this in Databases", cx);
    }
    /// The middle of the Database view: the tabs and the tab shown.
    pub fn db_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.db_restore(window, cx);
        div().flex_1().min_w_0().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden()
            .when(!self.wins.own_bar_hidden(), |d| d.child(self.db_tabs_bar(t, cx)))
            .child(self.db_tab_body(t, window, cx))
            .into_any_element()
    }
    pub fn db_confirm_cancel(&mut self) { if let Some(c) = self.db.confirm.take() { if c.act == Act::RunAll { self.db.queue.remove(&c.tab); } } }
    fn db_pop_item(t: &Theme, id: String, label: String, on: bool) -> gpui_kit::Stateful<gpui_kit::Div> { let t = *t; div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().flex().items_center().gap(px(8.)).px(px(10.)).min_h(px(30.)).rounded(px(7.)).text_size(px(13.)).hover(move |s| s.bg(t.hover)).when(on, |d| d.text_color(t.clay)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label)) }
    /// What floats over everything: the questions, a console's connection / database list, a cell's menu.
    pub fn db_overlays(&self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut v: Vec<AnyElement> = self.db_confirm_card(t, cx).into_iter().collect();
        v.extend(self.db_rec_card(t, cx));
        let pop = |_at: gpui_kit::Point<gpui_kit::Pixels>| div().occlude().w(px(300.)).max_h(px(360.)).p(px(4.)).flex().flex_col().rounded(px(10.)).bg(t.modal).border_1().border_color(t.bd2).shadow_lg()
            .on_mouse_down(gpui_kit::MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if let Some((tab, kind, at)) = self.db.picker.clone() {
            let cur = self.db.tabs.iter().find(|t| t.id == tab);
            // (its label, whether it is the one shown, the connection and database it means)
            let mut rows: Vec<(String, bool, Option<String>, String)> = vec![]; let mut said = None;
            if kind == "conn" {
                for c in self.db_conns() { rows.push((format!("{} · {}", c.name, c.env.label()), cur.is_some_and(|x| x.conn == c.id), Some(c.id.clone()), c.default_db())); }
            } else if let Some(x) = cur {
                match self.db.databases.get(&x.conn) {
                    Some(Ok(dbs)) => { let curdb = match &x.kind { TabKind::Console { db } => db.clone(), _ => String::new() };
                        rows.extend(dbs.iter().map(|d| (d.clone(), *d == curdb, None, d.clone()))); }
                    Some(Err(e)) => { said = Some(div().p(px(8.)).text_size(px(12.5)).text_color(t.red).child(e.clone())); }
                    None => { said = Some(div().p(px(8.)).flex().gap(px(6.)).text_size(px(12.5)).text_color(t.mu).child(spin(12., t.mu)).child("Loading databases…")); }
                }
            }
            // (it opens at the one shown)
            let (tt, n, at_row) = (*t, rows.len(), rows.iter().position(|r| r.1).unwrap_or(0));
            let list = long_rows("dbpick-list", rows, 30., move |_, i, (label, on, conn, db), _, cx| { let (tb, id, d) = (tab.clone(), conn.clone(), db.clone());
                Self::db_pop_item(&tt, format!("dbpick-{}-{i}", if conn.is_some() { "c" } else { "d" }), label.clone(), *on).w_full().on_click(cx.listener(move |w, _, _, cx| w.db_retarget(&tb, id.clone(), Some(d.clone()), None, cx))).into_any_element() }, window, cx).selected(at_row, window).w_full();
            v.push(popup_at(gpui_kit::point((at.x - px(12.)).max(px(8.)), at.y + px(14.)), pop(at).children(said).when(n > 0, |d| d.child(list))));
        }
        if let Some((tab, r, c, at)) = self.db.menu.clone() {
            let it = |id: &str, label: &str| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().px(px(10.)).min_h(px(30.)).flex().items_center().rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover)).child(label.to_string());
            let (t1, t2, t3, t4) = (tab.clone(), tab.clone(), tab.clone(), tab.clone());
            v.push(popup_at(gpui_kit::point((at.x - px(12.)).max(px(8.)), at.y + px(14.)), pop(at).w(px(220.))
                .child(it("dbm-cell", "Copy value").on_click(cx.listener(move |w, _, _, cx| w.db_copy(&t1, "cell", r, c, cx))))
                // (0.11.1) a table's cell set to NULL: an edit waiting for Submit
                // (0.14.0) a record of a database without SQL: its JSON, and Delete (asked first)
                .when(self.db.tabs.iter().any(|x| x.id == tab && matches!(x.kind, TabKind::Table { .. }) && x.rows.as_ref().and_then(|r| r.as_ref().ok()).is_some_and(|r| r.key_col.is_some())), |d| { let (t8, t9) = (tab.clone(), tab.clone());
                    d.child(it("dbm-json", "Edit as JSON…").on_click(cx.listener(move |w, _, window, cx| w.db_rec_open(&t8, Some(r), window, cx))))
                     .child(it("dbm-delete", "Delete record…").on_click(cx.listener(move |w, _, _, cx| w.db_ask_delete(&t9, r, cx)))) })
                .when(self.db.tabs.iter().any(|x| x.id == tab && matches!(x.kind, TabKind::Table { .. }) && self.db_conn(&x.conn).is_some_and(|c| c.engine.sql())), |d| { let t5 = tab.clone(); d.child(it("dbm-null", "Set to NULL").on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == t5) { t.edits.insert((r, c), None); t.editing = None; } w.db.menu = None; w.redraw(VIEW, cx); }))) })
                .child(it("dbm-row", "Copy row").on_click(cx.listener(move |w, _, _, cx| w.db_copy(&t2, "row", r, c, cx))))
                .child(it("dbm-csv", "Copy all rows as CSV").on_click(cx.listener(move |w, _, _, cx| w.db_copy(&t3, "csv", r, c, cx))))
                // (0.9.1) the downloads folder of Settings → Files (or asked where, when it says so)
                .child(it("dbm-export", &if self.saved.settings.download_ask { "Export CSV…".to_string() } else { format!("Export CSV to {}", crate::core::downloads::shown(&self.download_dir())) }).on_click(cx.listener(move |w, _, _, cx| w.db_copy(&t4, "export", r, c, cx))))
                ));
        }
        v
    }
    /// Copy a cell, a row or the rows shown (CSV), or save them as a CSV file in Downloads.
    pub fn db_copy(&mut self, tab: &str, what: &str, r: usize, c: usize, cx: &mut Context<Self>) {
        self.db.menu = None;
        let Some(t) = self.db.tabs.iter().find(|t| t.id == tab) else { return };
        let Some(Ok(rows)) = t.rows.clone() else { return };
        let cell = |v: &Option<String>| v.clone().unwrap_or_else(|| "NULL".into());
        let csv = |v: &str| if v.contains([',', '"', '\n', '\r']) { format!("\"{}\"", v.replace('"', "\"\"")) } else { v.to_string() };
        let all = || { let mut out = rows.cols.iter().map(|c| csv(&c.name)).collect::<Vec<_>>().join(","); for row in &rows.rows { out.push('\n'); out.push_str(&row.iter().map(|v| v.as_ref().map(|s| csv(s)).unwrap_or_default()).collect::<Vec<_>>().join(",")); } out.push('\n'); out };
        match what {
            "cell" => { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(rows.rows.get(r).and_then(|x| x.get(c)).map(cell).unwrap_or_default())); self.flash("Copied", cx); }
            "row" => { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(rows.rows.get(r).map(|x| x.iter().map(cell).collect::<Vec<_>>().join("\t")).unwrap_or_default())); self.flash("Row copied (tab-separated)", cx); }
            "csv" => { cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(all())); self.flash(&format!("{} rows copied as CSV", rows.rows.len()), cx); }
            _ => {
                let name: String = t.title.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect();
                // the downloads folder of Settings → Files, never over a file there ("name (2).csv"), or asked where
                let dir = self.download_dir();
                let (text, n, more) = (all(), rows.rows.len(), rows.more);
                let save = move |w: &mut Workspace, path: std::path::PathBuf, cx: &mut Context<Workspace>| match std::fs::write(&path, &text) {
                    Ok(()) => { let d = path.parent().map(|d| d.to_string_lossy().to_string()).unwrap_or_default(); w.flash_with_undo(&format!("Saved {n} rows to {}: {}{}", crate::core::downloads::shown(&d), path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default(), if more { " (the rows shown; narrow the query or page for more)" } else { "" }), crate::ui::shell::Undo::Downloaded(path.to_string_lossy().to_string()), cx); }
                    Err(e) => w.flash(&format!("Could not save: {e}"), cx),
                };
                if self.saved.settings.download_ask {
                    let rx = cx.prompt_for_new_path(std::path::Path::new(&dir), Some(&format!("{name}.csv")));
                    cx.spawn(async move |w, cx| { if let Ok(Ok(Some(p))) = rx.await { let _ = w.update(cx, |w, cx| save(w, p, cx)); } }).detach();
                } else {
                    let f = crate::core::downloads::unique_name(|x| std::path::Path::new(&dir).join(x).exists(), &format!("{name}.csv"));
                    save(self, std::path::Path::new(&dir).join(f), cx);
                }
            }
        }
        self.redraw(VIEW, cx);
    }
    /// The consoles kept from the last time, opened again the first time this project shows Databases.
    pub(crate) fn db_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // (0.15.0) its id and folder only (the whole project was copied at every frame)
        let Some(p) = self.project().map(|p| crate::core::store::ProjectRef { root: p.root.clone(), active: None, id: p.id.clone() }) else { return };
        if self.db.restored.contains(&p.id) { return }
        // a remote project's consoles are on the other Mac: once its store has come
        let consoles = match db_where(&p.root) {
            Some((mac, path)) => match self.db.remote_store.get(&mac) { Some(s) => s.folder(&path).consoles, None => { self.db_ask_remote_store(false); return } },
            None => self.db.store.folder(&p.root).consoles,
        };
        self.db.restored.insert(p.id.clone());
        for c in consoles.clone() {
            if self.db_conn(&c.conn).is_none() { continue }
            let id = self.db_new_tab(&c.conn, c.title.clone(), TabKind::Console { db: c.db.clone() }, window, cx);
            // (0.12.0) its id of last time (a window of its own holding it opens again with it)
            let id = if !c.id.is_empty() && !self.db.tabs.iter().any(|t| t.id == c.id) { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == id) { t.id = c.id.clone(); } if self.db.active.as_deref() == Some(id.as_str()) { self.db.active = Some(c.id.clone()); } c.id.clone() } else { id };
            if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == id) { t.auto = c.auto; if let Some(ed) = t.editor.clone() { ed.update(cx, |s, cx| s.set_value(c.sql.clone(), window, cx)); } }
        }
        if !consoles.is_empty() { self.db.hide_tabs = false; }
    }
    /// Keep each shown project's consoles in its store (called by the save loop); only what changed is written.
    pub fn db_sync_saved(&mut self, cx: &gpui_kit::App) -> bool {
        let projects: Vec<crate::core::store::ProjectRef> = self.saved.projects.iter().filter(|p| self.db.restored.contains(&p.id)).map(|p| crate::core::store::ProjectRef { root: p.root.clone(), active: None, id: p.id.clone() }).collect();
        for p in projects {
            let now: Vec<SavedConsole> = self.db.tabs.iter().filter(|t| t.project == p.id).filter_map(|t| match &t.kind { TabKind::Console { db } => Some(SavedConsole { id: t.id.clone(), conn: t.conn.clone(), db: db.clone(), title: t.title.clone(), sql: t.editor.as_ref().map(|e| e.read(cx).value().to_string()).unwrap_or_default(), auto: t.auto }), _ => None }).collect();
            let (kept, remote, folder) = match db_where(&p.root) {
                Some((mac, path)) => match self.db.remote_store.get(&mac) { Some(s) => (s.folder(&path).consoles, true, path), None => continue },
                None => (self.db.store.folder(&p.root).consoles, false, p.root.clone()),
            };
            if kept == now { continue }
            // the active project's store is the one db_store_edit writes: switch to it for the change
            let was = self.saved.active_id.clone(); self.saved.active_id = Some(p.id.clone());
            self.db_store_edit(remote, serde_json::json!({"op": "consoles", "folder": folder, "consoles": now}));
            self.saved.active_id = was;
        }
        false
    }

    /// One row of the connections' list (`db_panel`).
    fn db_row(&self, t: &Theme, conns: &[DbConn], r: DbRow, cx: &mut Context<Self>) -> Option<AnyElement> {
        let row = |id: String| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().min_h(px(28.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover));
        let c = match r { DbRow::Empty => None, DbRow::Conn(ci) | DbRow::Changes(ci) | DbRow::Failed(ci) | DbRow::Database(ci, _) | DbRow::Table(ci, ..) => Some(conns.get(ci)?) };
        let Some(c) = c else { return Some(div().p(px(10.)).text_size(px(13.)).text_color(t.mu).child("No databases yet. Add a connection: SQL, Redis, MongoDB, InfluxDB, vector databases, or a SQLite or DuckDB file; directly or through SSH. Passwords and keys stay in the system keychain.").into_any_element()) };
        let dbs = self.db.databases.get(&c.id);
        Some(match r {
            DbRow::Empty => return None,
            DbRow::Conn(ci) => {
            let open = self.db.expanded.contains(&c.id);
            let (id1, id2) = (c.id.clone(), c.id.clone());
            let busy = self.db.busy.contains(&c.id);
            // (0.15.0) its type being set up where it opens: the step instead of its address
            let step = self.db.setup.get(&c.id).filter(|_| busy).cloned();
            let tx = self.db.tx.get(&c.id).copied().unwrap_or_default();
            row(format!("dbc-{ci}")).child(icon(if open { "chevd" } else { "chev" }, 12., t.fa)).child(div().size(px(8.)).flex_none().rounded(px(4.)).bg(env_color(t, c.env)))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(c.name.clone())).child(div().relative().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.5)).text_color(t.fa).child(step.clone().unwrap_or_else(|| c.subtitle())).when(step.is_some(), |d| d.child(probe(format!("dbc-setup-{ci}"))))))
                .when(busy, |d| d.child(spin(12., t.mu))).when(tx.1 > 0, |d| d.child(div().flex_none().px(px(5.)).rounded(px(5.)).bg(t.amber.opacity(0.2)).text_color(t.amber).text_size(px(11.)).child(tx.1.to_string())))
                .when(matches!(self.db.databases.get(&c.id), Some(Ok(_))), |d| { let id4 = c.id.clone(); d.child(div().id(SharedString::from(format!("dbc-ref-{ci}"))).relative().child(probe(format!("dbc-ref-{ci}"))).flex_none().cursor_pointer().px(px(3.)).text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Refresh databases and tables").build(window, cx)).child("↻").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.db_refresh(&id4, cx); }))) })
                .when(matches!(self.db.databases.get(&c.id), Some(Ok(_))), |d| { let id3 = c.id.clone(); d.child(div().id(SharedString::from(format!("dbc-disc-{ci}"))).relative().child(probe(format!("dbc-disc-{ci}"))).flex_none().cursor_pointer().px(px(3.)).text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.red)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Disconnect").build(window, cx)).child("⏏").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.db_ask_disconnect(&id3, cx); }))) })
                .child(div().id(SharedString::from(format!("dbc-edit-{ci}"))).relative().child(probe(format!("dbc-edit-{ci}"))).flex_none().cursor_pointer().px(px(4.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("⋯").on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.db_open_dialog(Some(id2.clone()), window, cx); })))
                .on_click(cx.listener(move |w, _, _, cx| w.db_toggle_conn(&id1, cx))).into_any_element()
            }
            DbRow::Changes(ci) => {
                let tx = self.db.tx.get(&c.id).copied().unwrap_or_default();
                let (k1, k2) = (c.id.clone(), c.id.clone());
                let mini = |idn: String, label: &str, strong: bool| div().id(SharedString::from(idn.clone())).relative().child(probe(idn)).flex_none().cursor_pointer().h(px(22.)).px(px(8.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).when(strong, |d| d.bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD)).when(!strong, |d| d.bg(t.chip).hover(|s| s.bg(t.hover))).child(label.to_string());
                div().ml(px(22.)).mr(px(4.)).my(px(2.)).px(px(8.)).py(px(5.)).rounded(px(7.)).bg(t.amber.opacity(0.12)).flex().flex_wrap().items_center().gap(px(6.)).text_size(px(12.))
                    .child(div().flex_1().min_w(px(90.)).text_color(t.amber).child(format!("{} change{} waiting{}", tx.1, if tx.1 == 1 { "" } else { "s" }, self.db.tx_by.get(&c.id).map(|b| format!(" · {b}'s")).unwrap_or_default())))
                    .child(mini(format!("dbc-rb-{ci}"), "Roll back", false).on_click(cx.listener(move |w, _, _, cx| w.db_commit(&k1, false, cx))))
                    .child(mini(format!("dbc-commit-{ci}"), "Commit", true).on_click(cx.listener(move |w, _, _, cx| w.db_commit(&k2, true, cx)))).into_any_element()
            }
            DbRow::Failed(_) => { let e = dbs?.as_ref().err()?; let id = c.id.clone();
                div().pl(px(26.)).pr(px(8.)).py(px(4.)).flex().flex_col().items_start().gap(px(5.)).text_size(px(12.)).text_color(t.red).child(e.clone()).children(self.db_install(t, "db-install", &c.id, e, cx, move |w, _, cx| w.db_connect_again(&id, cx))).into_any_element() }
            DbRow::Database(ci, di) => {
                let d = dbs?.as_ref().ok()?.get(di)?;
                    let k = key(&c.id, d); let dopen = self.db.expanded.contains(&k);
                    let (c1, d1, c2, d2) = (c.id.clone(), d.clone(), c.id.clone(), d.clone());
                    row(format!("dbd-{ci}-{di}")).pl(px(22.)).child(icon(if dopen { "chevd" } else { "chev" }, 11., t.fa)).child(icon("database", 13., t.blue)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(d.clone()))
                        .child(div().id(SharedString::from(format!("dbq-{ci}-{di}"))).relative().child(probe(format!("dbq-{ci}-{di}"))).flex_none().cursor_pointer().px(px(6.)).h(px(20.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(11.)).text_color(t.mu).hover(|s| s.text_color(t.tx)).child(if c.engine.sql() { "SQL" } else { "Console" })
                            .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.db_open_console(&c2, &d2, None, window, cx); })))
                        .on_click(cx.listener(move |w, _, _, cx| w.db_toggle_db(&c1, &d1, cx))).into_any_element()
            }
            DbRow::Table(ci, di, ti) => {
                let d = dbs?.as_ref().ok()?.get(di)?; let tb = self.db.tables.get(&key(&c.id, d))?.get(ti)?;
                        let (c3, d3, n3) = (c.id.clone(), d.clone(), tb.name.clone());
                        row(format!("dbt-{ci}-{di}-{ti}")).pl(px(44.)).child(icon("table", 12., if tb.kind == "view" { t.clay } else { t.mu })).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(table_label(&tb.name)))
                            .when_some(tb.rows, |d, n| d.child(div().flex_none().text_size(px(11.)).text_color(t.fa).child(short_n(n))))
                            .on_click(cx.listener(move |w, _, window, cx| w.db_open_table(&c3, &d3, &n3, None, window, cx))).into_any_element()
            }
        })
    }

    pub fn db_panel(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.db.search.is_none() { self.db.search = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Search tables"))); }
        self.db_ask_remote_store(false);
        self.db_restore(window, cx);
        let conns = self.db_conns();
        let q = self.db.search.as_ref().map(|s| s.read(cx).value().to_lowercase()).unwrap_or_default();
        // what the list shows, row by row: a database can have thousands of tables, only the rows in view are built
        let mut rows: Vec<DbRow> = vec![];
        if conns.is_empty() { rows.push(DbRow::Empty); }
        for (ci, c) in conns.iter().enumerate() {
            rows.push(DbRow::Conn(ci));
            if self.db.tx.get(&c.id).is_some_and(|x| x.1 > 0) { rows.push(DbRow::Changes(ci)); }
            if !self.db.expanded.contains(&c.id) { continue }
            match self.db.databases.get(&c.id) {
                None => {}
                Some(Err(_)) => rows.push(DbRow::Failed(ci)),
                Some(Ok(dbs)) => for (di, d) in dbs.iter().enumerate() {
                    rows.push(DbRow::Database(ci, di)); let k = key(&c.id, d);
                    if !self.db.expanded.contains(&k) { continue }
                    rows.extend(self.db.tables.get(&k).into_iter().flatten().enumerate().filter(|(_, x)| q.is_empty() || x.name.to_lowercase().contains(&q)).map(|(ti, _)| DbRow::Table(ci, di, ti)));
                },
            }
        }
        let (tt, conns2) = (*t, std::rc::Rc::new(conns.clone()));
        let list = long_column("db-list", rows.len(), 29., cx.processor(move |w: &mut Workspace, i: usize, _window, cx| div().w_full().pb(px(1.)).children(rows.get(i).and_then(|r| w.db_row(&tt, &conns2, *r, cx))).into_any_element()), window, cx).size_full().p(px(6.));
        div().w(px(self.saved.layout.db)).flex_none().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden()
            .child(div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(12.)).border_b_1().border_color(t.bd).child(icon("database", 15., t.blue)).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::SEMIBOLD).child("Databases"))
                .when(!conns.is_empty(), |d| d.child(div().id("db-new-sql").relative().child(probe("db-new-sql")).flex_none().cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().gap(px(4.)).rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(icon("term", 12., t.on_clay)).child("SQL")
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("New SQL console").build(window, cx))
                    .on_click(cx.listener(|w, _, window, cx| w.db_new_console(window, cx)))))
                // (0.11.1) connections the project names elsewhere (.env, DataGrip, DBeaver), brought in at once
                .when_some(self.db_found_new(), |d, n| d.child(div().id("db-import").relative().child(probe("db-import")).flex_none().cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).hover(|s| s.bg(t.hover)).child(format!("Import ({n})"))
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("From .env, DataGrip or DBeaver (passwords are typed once here)").build(window, cx))
                    .on_click(cx.listener(|w, _, _, cx| w.db_import(cx)))))
                .child(div().id("db-add").relative().child(probe("db-add")).flex_none().cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().gap(px(4.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).hover(|s| s.bg(t.hover)).child(icon("plus", 12., t.mu)).child("Add")
                    .on_click(cx.listener(|w, _, window, cx| w.db_open_dialog(None, window, cx)))))
            // (0.11.1) a project folder that moved: the connections kept for its old path (gone, same name) are offered,
            // never moved by themselves (another project of that name, or a disk not mounted now, must not take them)
            .when_some(self.project().filter(|p| !crate::core::remote::is_remote(&p.root)).and_then(|p| self.db.store.moved_from(&p.root).map(|o| (o, p.root.clone()))), |d, (old, root)| d.child(div().relative().child(probe("db-moved")).mx(px(8.)).my(px(6.)).p(px(8.)).rounded(px(8.)).bg(t.island2).flex().flex_col().gap(px(6.)).text_size(px(12.5))
                .child(div().text_color(t.mu).child(format!("Connections kept for {old} (that folder is gone)")))
                .child(div().flex().child(div().id("db-moved-yes").relative().child(probe("db-moved-yes")).cursor_pointer().h(px(24.)).px(px(9.)).flex().items_center().rounded(px(6.)).bg(t.chip).hover(|s| s.bg(t.hover)).child("Bring them here")
                    .on_click(cx.listener(move |w, _, _, cx| { let (o2, r2) = (old.clone(), root.clone()); let _ = crate::core::db::store::update_at(&w.db.store_path, |st| st.rekey(&o2, &r2)); w.db_refresh_store(); w.flash("Its connections, consoles and bookmarks are here now", cx); cx.notify(); }))))))
            .when_some(self.db.search.clone(), |d, s| d.child(div().px(px(10.)).py(px(8.)).border_b_1().border_color(t.bd).child(Input::new(&s).small())))
            .child(div().flex_1().min_h_0().child(list))
            .children({ let saved = self.db_saved_queries(); (!saved.is_empty()).then(|| div().flex_none().max_h(px(220.)).flex().flex_col().border_t_1().border_color(t.bd)
                .child(div().px(px(12.)).pt(px(8.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("SAVED QUERIES"))
                .child({ let tt = *t; long_rows("db-saved", saved, 26., move |_, i, (name, path), _, cx| { let t = &tt; let (n2, path) = (name.clone(), path.clone());
                    div().id(SharedString::from(format!("dbsq-{i}"))).relative().child(probe(format!("dbsq-{i}"))).cursor_pointer().w_full().h(px(26.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover))
                        .child(icon("file", 12., t.mu)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name.clone()))
                        .on_click(cx.listener(move |w, _, window, cx| w.db_open_saved(&n2, &path, window, cx))).into_any_element() }, window, cx).w_full().px(px(6.)).pb(px(6.)) })) })
            .into_any_element()
    }

    /// A new SQL console: on the connection of the tab you are in (its database), else the first connection.
    pub fn db_new_console(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cur = self.db.active.as_ref().and_then(|a| self.db.tabs.iter().find(|t| &t.id == a)).map(|t| (t.conn.clone(), match &t.kind { TabKind::Table { db, .. } | TabKind::Console { db } => db.clone() }));
        let Some((conn, db)) = cur.or_else(|| self.db_conns().first().map(|c| (c.id.clone(), c.default_db()))) else { self.flash("Add a connection first", cx); return };
        let id = self.db_open_console(&conn, &db, None, window, cx);
        if let Some(ed) = self.db.tabs.iter().find(|t| t.id == id).and_then(|t| t.editor.clone()) { ed.update(cx, |s, cx| s.focus(window, cx)); }
    }
    /// Reload a connection's databases and the tables of the databases that are open.
    /// (0.18.2) Install next to an error of a connection whose type needs a tool that is not there; then `again`.
    fn db_install(&self, t: &Theme, id: &str, conn: &str, err: &str, cx: &mut Context<Self>, again: impl Fn(&mut Workspace, &mut Window, &mut Context<Workspace>) + Clone + 'static) -> Option<AnyElement> {
        crate::core::installs::wanted(err)?; let root = self.db_conn(conn).filter(|c| c.from_here).map_or_else(|| self.db_root(), |_| String::new());
        self.inst_button(t, id, err, &root, cx, again)
    }
    /// The project's machine, when that is another one ("": this device).
    fn db_root(&self) -> String { self.project().map(|p| p.root.clone()).filter(|r| crate::core::remote::is_remote(r)).unwrap_or_default() }
    fn db_connect_again(&mut self, conn: &str, cx: &mut Context<Self>) { self.db.databases.remove(conn); self.db.busy.insert(conn.to_string()); self.db_req(format!("dbs\u{1}{conn}"), conn, DbOp::Connect); self.redraw(VIEW, cx); }
    fn db_refresh(&mut self, conn: &str, cx: &mut Context<Self>) {
        // (0.14.0) completion's names too, and table lists of databases that are not open (read again when needed)
        self.db_forget_names(conn);
        let pre = format!("{conn}\u{1}");
        let open_now = self.db.expanded.clone();
        self.db.tables.retain(|k, _| !k.starts_with(&pre) || open_now.contains(k));
        self.db.busy.insert(conn.to_string());
        self.db_req(format!("dbs\u{1}{conn}"), conn, DbOp::Databases);
        let open: Vec<String> = self.db.expanded.iter().filter_map(|k| k.strip_prefix(&format!("{conn}\u{1}")).map(str::to_string)).collect();
        for d in open { self.db_req(format!("tables\u{1}{conn}\u{1}{d}"), conn, DbOp::Tables { db: d }); }
        self.redraw(VIEW, cx);
    }
    fn db_tabs_bar(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let gw = self.wins.cur_id();
        let active = self.db_shown();
        let order: Vec<String> = self.db_visible().iter().map(|x| x.id.clone()).collect(); let n = order.len();
        let hint = self.wins.hint_at(gw, "db");
        let conns = self.db_conns();
        div().h(px(42.)).flex_none().flex().items_center().gap(px(4.)).px(px(8.)).border_b_1().border_color(t.bd)
            // (0.15.0) the one tab bar: "+" stays at its end however many tabs are open
            .child(self.tab_bar(gw, "db", "db-tabs", order.iter().position(|x| Some(x.as_str()) == active.as_deref()), self.db_visible().into_iter().enumerate().map(|(i, x)| { let on = active.as_deref() == Some(&x.id); let (id1, id2) = (x.id.clone(), x.id.clone());
                let (drag_id, menu_id, pid) = (x.id.clone(), x.id.clone(), x.project.clone());
                let env = conns.iter().find(|c| c.id == x.conn).map(|c| c.env).unwrap_or_default();
                self.bar_tab(div().id(SharedString::from(format!("dbtab-{}", x.id))).relative().child(probe(format!("dbtab-{}", x.id))).cursor_pointer().h(px(30.)).px(px(10.)).flex().items_center().gap(px(6.)).rounded(px(8.)).text_size(px(13.))
                    .when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                    .child(div().flex_none().size(px(6.)).rounded(px(3.)).bg(env_color(t, env))).child(div().flex_none().child(icon(if matches!(x.kind, TabKind::Console { .. }) { "term" } else { "table" }, 12., t.mu)))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.title.clone()))
                    .child(div().id(SharedString::from(format!("dbtabx-{}", x.id))).relative().child(probe(format!("dbtabx-{}", x.id))).flex_none().rounded(px(4.)).hover(|s| s.bg(t.bd2)).child(icon("x", 11., t.fa)).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.db_close_tab(&id2, true, cx); })))
                    .on_click(cx.listener(move |w, _, _, cx| { w.db.active = Some(id1.clone()); w.redraw(VIEW, cx); }))
                    // (0.12.0) drag onto another tab to put it there; out of the bar, into a window of its own; a right-click: its menu
                    .when(hint == Some(i), |d| d.border_l_2().border_color(t.clay)).when(hint == Some(n) && i + 1 == n, |d| d.border_r_2().border_color(t.clay))
                    .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); w.wins.tab_menu = Some((crate::core::store::Piece { kind: "db".into(), id: menu_id.clone(), pid: pid.clone() }, e.position)); w.redraw(OVER, cx); }))
                    .on_drag(crate::ui::chat::TabDrag::tab(crate::core::store::Piece { kind: "db".into(), id: drag_id, pid: x.project.clone() }, "db", x.title.clone()), |d, grab, window, cx| crate::ui::wins::ghost(d, grab, window, cx)),
                    gw, "db", crate::ui::wins::main_key("db", &x.id), ("db", &x.id), Some(SharedString::from(x.title.clone())), cx)
                     }).collect(),
                (!conns.is_empty()).then(|| div().id("db-tab-new").relative().child(probe("db-tab-new")).cursor_pointer().size(px(28.)).flex_none().flex().items_center().justify_center().rounded(px(8.)).hover(|s| s.bg(t.hover)).child(icon("plus", 14., t.mu))
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("New SQL console").build(window, cx))
                    .on_click(cx.listener(|w, _, window, cx| w.db_new_console(window, cx))).into_any_element()).into_iter().collect(), false))
            .into_any_element()
    }

    fn db_tab_body(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        // (0.12.0) its filter or console works in whichever window shows it
        if let Some(x) = self.db_shown().and_then(|id| self.db.tabs.iter().find(|t| t.id == id)).map(|t| (t.filter.clone(), t.editor.clone())) { if let Some(f) = x.0 { self.adopt_input(&f, window, cx); } if let Some(e) = x.1 { self.adopt_editor(&e, window, cx); } }
        let Some(id) = self.db_shown() else {
            let has = !self.db_conns().is_empty();
            return div().flex_1().flex().flex_col().items_center().justify_center().gap(px(14.)).p(px(20.)).text_color(t.mu).text_size(px(13.5))
                .child(div().max_w(px(460.)).text_center().child(if has { "Open a table on the left, or write SQL in a console. Or ask Claude: it can read your data, write queries and show results here." } else { "Add a connection on the left to start." }))
                .when(has, |d| d.child(div().id("db-empty-sql").relative().child(probe("db-empty-sql")).cursor_pointer().h(px(32.)).px(px(14.)).flex().items_center().gap(px(6.)).rounded(px(8.)).bg(t.clay).text_color(t.on_clay).font_weight(FontWeight::SEMIBOLD).child(icon("term", 13., t.on_clay)).child("New SQL console")
                    .on_click(cx.listener(|w, _, window, cx| w.db_new_console(window, cx)))))
                .into_any_element()
        };
        // (0.14.0) the bar of the new types and of time (made first: it may make its boxes)
        let kindbar = self.db_kind_bar(t, &id, window, cx);
        let Some(tab) = self.db.tabs.iter().find(|x| x.id == id) else { return div().into_any_element() };
        let conn = tab.conn.clone();
        let cfg = self.db_tab_cfg(&id);
        let sqlish = cfg.as_ref().is_none_or(|c| c.engine.sql());
        let skey = cfg.as_ref().map(|c| c.key()).unwrap_or(conn.clone());
        let tx = self.db.tx.get(&skey).copied().unwrap_or_default();
        let b = |idn: String, label: &str| div().id(SharedString::from(idn.clone())).relative().child(probe(idn)).cursor_pointer().h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        // manual commit: what waits, and Commit / Roll back
        let txbar = (tx.1 > 0).then(|| { let (c1, c2) = (skey.clone(), skey.clone());
            div().flex_none().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.)).bg(t.amber.opacity(0.12)).border_b_1().border_color(t.amber.opacity(0.4)).text_size(px(13.))
                .child(div().flex_1().min_w_0().child(format!("{} change{} not committed{}", tx.1, if tx.1 == 1 { "" } else { "s" }, cfg.as_ref().map(|c| format!(" on {}", c.name)).unwrap_or_default())))
                .child(b("db-rollback".into(), "Roll back").on_click(cx.listener(move |w, _, _, cx| w.db_commit(&c1, false, cx))))
                .child(div().id("db-commit").relative().child(probe("db-commit")).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child("Commit").on_click(cx.listener(move |w, _, _, cx| w.db_commit(&c2, true, cx)))) });
        let (conn, again) = (tab.conn.clone(), id.clone());
        let msg = tab.msg.clone().map(|(m, err)| div().flex_none().px(px(12.)).py(px(5.)).border_b_1().border_color(t.bd).flex().flex_wrap().items_center().gap(px(8.)).text_size(px(12.5)).font_family(MONO).text_color(if err { t.red } else { t.mu }).child(div().max_w_full().child(m.clone()))
            .children(err.then(|| self.db_install(t, "db-msg-install", &conn, &m, cx, move |w, _, cx| if w.db.tabs.iter().any(|t| t.id == again && matches!(t.kind, TabKind::Console { .. })) { w.db_run(&again, cx) })).flatten()));
        match &tab.kind {
            TabKind::Table { db, table } => {
                let (id1, id2, id3, id4, id5) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
                let view = tab.view;
                let shown = tab.rows.as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.rows.len() as u64).unwrap_or(0);
                let pager = match tab.total { Some(n) if shown > 0 => format!("{}–{} of {}", tab.offset + 1, tab.offset + shown, n), Some(n) => format!("0 of {n}"), None => String::new() };
                let more = tab.rows.as_ref().and_then(|r| r.as_ref().ok()).is_some_and(|r| r.more);
                let edits = tab.edits.len();
                let seg = |v: &'static str, l: &str| { let on = view == v; let i = id.clone(); div().id(SharedString::from(format!("dbv-{v}"))).relative().child(probe(format!("dbv-{v}"))).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l.to_string())
                    .on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == i) { t.view = v; } w.redraw(VIEW, cx); })) };
                let filter = tab.filter.clone();
                let toolbar = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(10.)).py(px(7.)).border_b_1().border_color(t.bd)
                    .child(div().flex().p(px(2.)).rounded(px(8.)).bg(t.island2).child(seg("data", "Data")).child(seg("structure", "Structure")).child(seg("ddl", if sqlish { "DDL" } else { "Details" })))
                    .when(view == "data", |d| d.child(div().flex_1().min_w(px(200.)).when_some(filter, |d, f| d.child(div().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == id1) { t.offset = 0; } w.db_reload(&id1, cx); } })).child(Input::new(&f).small()))))
                        .child(b("db-refresh".into(), "Refresh").on_click(cx.listener(move |w, _, _, cx| w.db_reload(&id2, cx))))
                        .child(div().text_size(px(12.)).text_color(t.fa).child(pager))
                        .child(b("db-prev".into(), "‹").when(tab.offset == 0, |d| d.opacity(0.4)).on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == id3) { if t.offset == 0 { return } t.offset = t.offset.saturating_sub(PAGE as u64); } w.db_reload(&id3, cx); })))
                        .child(b("db-next".into(), "›").when(!more, |d| d.opacity(0.4)).on_click(cx.listener(move |w, _, _, cx| { let go = w.db.tabs.iter().find(|t| t.id == id4).and_then(|t| t.rows.as_ref()).and_then(|r| r.as_ref().ok()).is_some_and(|r| r.more); if !go { return } if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == id4) { t.offset += PAGE as u64; } w.db_reload(&id4, cx); }))));
                let editbar = (edits > 0).then(|| { let (i1, i2) = (id5.clone(), id5.clone());
                    div().flex_none().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.)).bg(t.blue.opacity(0.1)).border_b_1().border_color(t.blue.opacity(0.35)).text_size(px(13.))
                        .child(div().flex_1().min_w_0().child(format!("{edits} cell{} edited", if edits == 1 { "" } else { "s" })))
                        .child(b("db-discard".into(), "Discard").on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == i1) { t.edits.clear(); } w.redraw(VIEW, cx); })))
                        .child(div().id("db-submit").relative().child(probe("db-submit")).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).bg(t.blue).text_color(gpui_kit::white()).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child("Submit").on_click(cx.listener(move |w, _, _, cx| w.db_submit_edits(&i2, cx)))) });
                let body: AnyElement = match view {
                    "structure" => self.db_structure(t, &conn, db, table, window, cx),
                    "ddl" => div().id("db-ddl").flex_1().min_h_0().overflow_scroll().p(px(14.)).font_family(MONO).text_size(px(12.5)).child(tab.describe.as_ref().map(|d| d.ddl.clone()).unwrap_or_else(|| "Loading…".into())).into_any_element(),
                    _ => self.db_result_view(t, &id, true, window, cx),
                };
                div().flex_1().min_h_0().flex().flex_col().children(txbar).child(toolbar).when(view == "data", |d| d.children(kindbar)).children(editbar).children(msg).child(body).into_any_element()
            }
            TabKind::Console { .. } => {
                let ed = tab.editor.clone().unwrap();
                let (i1, i2, c1, c2, c3) = (id.clone(), id.clone(), skey.clone(), conn.clone(), conn.clone());
                let loading = tab.loading;
                let manual = cfg.as_ref().is_some_and(|c| !c.auto_commit());
                // where this console runs: its connection, its database, its commit mode
                let curdb = match &tab.kind { TabKind::Console { db } => db.clone(), _ => String::new() };
                let chip = |idn: &str, label: String, color: gpui_kit::Hsla| div().id(SharedString::from(idn.to_string())).relative().child(probe(idn.to_string())).flex_none().max_w(px(260.)).cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().gap(px(5.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).hover(|s| s.bg(t.hover))
                    .child(div().size(px(7.)).flex_none().rounded(px(4.)).bg(color)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(label)).child(icon("chevd", 10., t.fa));
                let (pc, pd, ma, mm, cm, rb) = (id.clone(), id.clone(), id.clone(), id.clone(), skey.clone(), skey.clone());
                let cconn = conn.clone();
                let target = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(10.)).py(px(6.)).border_b_1().border_color(t.bd).bg(t.island2.opacity(0.5))
                    .child(chip("db-pick-conn", cfg.as_ref().map(|c| format!("{} · {}", c.name, c.env.label())).unwrap_or("Choose a connection".into()), cfg.as_ref().map(|c| env_color(t, c.env)).unwrap_or(t.fa))
                        .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("The connection this console runs on").build(window, cx))
                        .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); w.db.picker = Some((pc.clone(), "conn", e.position())); w.redraw(OVER, cx); })))
                    .child(chip("db-pick-db", if curdb.is_empty() { format!("No {}", cfg.as_ref().map(|c| c.level_word()).unwrap_or("database")) } else { curdb.clone() }, t.blue)
                        .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("The database or schema its statements run in").build(window, cx))
                        .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); if !matches!(w.db.databases.get(&cconn), Some(Ok(_))) { w.db_req(format!("dbs\u{1}{cconn}"), &cconn.clone(), DbOp::Databases); } w.db.picker = Some((pd.clone(), "db", e.position())); w.redraw(OVER, cx); })))
                    .child(div().flex_1())
                    .child(div().flex().flex_none().p(px(2.)).rounded(px(8.)).bg(t.island2)
                        .child(div().id("db-auto").relative().child(probe("db-auto")).cursor_pointer().h(px(22.)).px(px(9.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).when(!manual, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(manual, |d| d.text_color(t.mu)).child("Auto commit")
                            .on_click(cx.listener(move |w, _, _, cx| w.db_retarget(&ma, None, None, Some(Some(true)), cx))))
                        .child(div().id("db-manual").relative().child(probe("db-manual")).cursor_pointer().h(px(22.)).px(px(9.)).flex().items_center().rounded(px(6.)).text_size(px(12.)).when(manual, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!manual, |d| d.text_color(t.mu)).child("Manual")
                            .on_click(cx.listener(move |w, _, _, cx| w.db_retarget(&mm, None, None, Some(Some(false)), cx)))))
                    .when(manual, |d| d.child(b("db-tb-rollback".into(), "Roll back").when(tx.1 == 0, |d| d.opacity(0.45)).on_click(cx.listener(move |w, _, _, cx| w.db_commit(&rb, false, cx))))
                        .child(div().id("db-tb-commit").relative().child(probe("db-tb-commit")).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().gap(px(5.)).rounded(px(7.)).bg(if tx.1 > 0 { t.clay } else { t.chip }).text_color(if tx.1 > 0 { t.on_clay } else { t.mu }).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(if tx.1 > 0 { format!("Commit {}", tx.1) } else { "Commit".into() })
                            .on_click(cx.listener(move |w, _, _, cx| w.db_commit(&cm, true, cx)))));
                let toolbar = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(10.)).py(px(7.)).border_b_1().border_color(t.bd)
                    .child(div().id("db-run").relative().child(probe("db-run")).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().gap(px(6.)).rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(icon("play", 11., t.on_clay)).child("Run").child(div().opacity(0.7).child("⌘⏎"))
                        .on_click(cx.listener(move |w, _, _, cx| w.db_run(&i1, cx))))
                    .child({ let i = id.clone(); b("db-runall".into(), "Run all").tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Run every statement, one after another (⌥⌘⏎)").build(window, cx)).on_click(cx.listener(move |w, _, _, cx| w.db_run_all(&i, cx))) })
                    .when(loading, |d| d.child(b("db-stop".into(), "Stop").on_click(cx.listener(move |w, _, _, cx| w.db_cancel(&c1, cx)))))
                    .child(b("db-explain".into(), "Explain").on_click(cx.listener(move |w, _, _, cx| { let Some(t) = w.db.tabs.iter().find(|t| t.id == i2) else { return }; let Some(ed) = t.editor.clone() else { return }; let sql = { let s = ed.read(cx); safety::statement_at(&s.value(), s.cursor()) }; let tab = i2.clone(); let _ = &c2; w.db_explain(&tab, &sql, cx); })))
                    .child({ let i = id.clone(); b("db-save".into(), "Save").on_click(cx.listener(move |w, _, window, cx| { let inp = cx.new(|cx| InputState::new(window, cx).placeholder("Name, then Enter")); inp.update(cx, |s, cx| s.focus(window, cx)); w.db.saving = Some((i.clone(), inp)); w.redraw(VIEW, cx); })) })
                    .child({ let i = id.clone(); let on = self.db.show_history.contains(&id); b("db-history".into(), if on { "Result" } else { "History" }).on_click(cx.listener(move |w, _, _, cx| { if !w.db.show_history.remove(&i) { w.db.show_history.insert(i.clone()); } w.redraw(VIEW, cx); })) })
                    .when_some(self.db.saving.clone().filter(|(t, _)| *t == id), |d, (_, inp)| { let i = id.clone(); d.child(div().w(px(220.)).on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { let n = w.db.saving.as_ref().map(|s| s.1.read(cx).value().to_string()).unwrap_or_default(); w.db_save_query(&i, &n, cx); } else if e.keystroke.key == "escape" { w.db.saving = None; w.redraw(VIEW, cx); } })).child(Input::new(&inp).small()))
                        // ✓ saves, ✕ leaves it (Enter and Esc as well): by a tap too
                        .child({ let i2 = id.clone(); b("db-save-ok".into(), "✓").on_click(cx.listener(move |w, _, _, cx| { let n = w.db.saving.as_ref().map(|s| s.1.read(cx).value().to_string()).unwrap_or_default(); w.db_save_query(&i2, &n, cx); })) })
                        .child(b("db-save-no".into(), "✕").on_click(cx.listener(|w, _, _, cx| { w.db.saving = None; w.redraw(VIEW, cx); }))) })
                    ;
                let _ = c3;
                let ide = id.clone();
                div().flex_1().min_h_0().flex().flex_col().child(target).children(txbar).child(toolbar).children(kindbar)
                    .child(div().h(gpui_kit::relative(0.38)).flex_none().border_b_1().border_color(t.bd).font_family(MONO).text_size(px(13.5))
                        .on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, window, cx| { let m = &e.keystroke.modifiers;
                            if e.keystroke.key == "enter" && m.platform && m.alt { cx.stop_propagation(); w.db_run_all(&ide, cx); }
                            else if e.keystroke.key == "enter" && m.platform { cx.stop_propagation(); w.db_run(&ide, cx); }
                            // ⌘S: save the query (its name box)
                            else if e.keystroke.key == "s" && m.platform && !m.shift { cx.stop_propagation(); let inp = cx.new(|cx| InputState::new(window, cx).placeholder("Name, then Enter")); inp.update(cx, |s, cx| s.focus(window, cx)); w.db.saving = Some((ide.clone(), inp)); w.redraw(VIEW, cx); } }))
                        .child(Editor::new(&ed).bordered(false).h_full()))
                    .children(msg)
                    .child(if self.db.show_history.contains(&id) { self.db_history(t, &id, &conn, window, cx) } else if loading { div().flex_1().flex().items_center().justify_center().gap(px(8.)).text_color(t.mu).child(spin(14., t.clay)).child("Running…").into_any_element() } else { self.db_result_view(t, &id, false, window, cx) })
                    .into_any_element()
            }
        }
    }
    /// What you ran on this connection: click one to put it back in the console.
    fn db_history(&self, t: &Theme, tab: &str, conn: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let items: Vec<(String, bool)> = self.db.history.iter().filter(|h| h.0 == conn).map(|h| (h.1.clone(), h.2)).collect();
        if items.is_empty() { return div().flex_1().flex().items_center().justify_center().text_color(t.mu).text_size(px(13.)).child("Nothing run on this connection yet").into_any_element() }
        let (tt, tab) = (*t, tab.to_string());
        div().flex_1().min_h_0().child(long_rows(SharedString::from(format!("db-hist-{tab}")), items, 32., move |_, i, (sql, ok), _, cx| { let (t, ok) = (&tt, *ok); let (tb, s2) = (tab.clone(), sql.clone());
            div().w_full().id(SharedString::from(format!("dbhi-{i}"))).relative().child(probe(format!("dbhi-{i}"))).cursor_pointer().px(px(10.)).py(px(6.)).flex().gap(px(8.)).rounded(px(7.)).font_family(MONO).text_size(px(12.5)).hover(|s| s.bg(t.hover))
                .child(div().size(px(6.)).mt(px(6.)).flex_none().rounded(px(3.)).bg(if ok { t.green } else { t.red })).child(div().min_w_0().overflow_hidden().max_h(px(54.)).child(sql.clone()))
                .on_click(cx.listener(move |w, _, window, cx| { if let Some(ed) = w.db.tabs.iter().find(|t| t.id == tb).and_then(|t| t.editor.clone()) { ed.update(cx, |s, cx| s.set_value(s2.clone(), window, cx)); } w.db.show_history.remove(&tb); w.redraw(VIEW, cx); })).into_any_element() }, window, cx).size_full().p(px(6.)))
            .into_any_element()
    }
    fn db_explain(&mut self, tab: &str, sql: &str, cx: &mut Context<Self>) {
        let Some(conn) = self.db.tabs.iter().find(|t| t.id == tab).map(|t| t.conn.clone()) else { return };
        if sql.trim().is_empty() { return }
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) { t.msg = Some(("Explaining…".into(), false)); }
        match self.db_tab_cfg(tab) { Some(c) => self.db_req_cfg(format!("explain\u{1}{tab}"), c, DbOp::Explain { sql: sql.to_string() }), None => self.db_req(format!("explain\u{1}{tab}"), &conn, DbOp::Explain { sql: sql.to_string() }) }
        self.redraw(VIEW, cx);
    }

    fn db_structure(&self, t: &Theme, conn: &str, db: &str, table: &str, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.db.tabs.iter().find(|x| matches!(&x.kind, TabKind::Table { db: a, table: b } if a == db && b == table) && x.conn == conn).and_then(|x| x.describe.clone()) else { return div().p(px(14.)).text_color(t.mu).child("Loading…").into_any_element() };
        let cell = |s: String, w: f32| div().w(px(w)).flex_none().overflow_hidden().whitespace_nowrap().text_ellipsis().child(s);
        #[derive(Clone, Copy)] enum Row { Cols, Col(usize), Indexes, Index(usize), Keys, Key(usize) }
        let mut rows = vec![Row::Cols]; rows.extend((0..d.columns.len()).map(Row::Col)); rows.push(Row::Indexes); rows.extend((0..d.indexes.len()).map(Row::Index));
        if !d.fks.is_empty() { rows.push(Row::Keys); rows.extend((0..d.fks.len()).map(Row::Key)); }
        let (tt, place) = (*t, (conn.to_string(), db.to_string()));
        let list = long_rows(SharedString::from(format!("db-structure:{conn}:{db}:{table}")), rows, 27., move |_, _, r, _, cx| {
            let t = &tt; let title = |s: &'static str| div().mt(px(14.)).text_color(t.fa).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(s);
            let row = match *r {
                Row::Cols => div().flex().gap(px(8.)).text_color(t.fa).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(cell("COLUMN".into(), 200.)).child(cell("TYPE".into(), 220.)).child(cell("NULL".into(), 60.)).child(cell("KEY".into(), 60.)).child(cell("DEFAULT".into(), 140.)).child(cell("NOTES".into(), 260.)),
                Row::Col(i) => { let c = &d.columns[i]; div().relative().child(probe(format!("dbcol-{i}"))).flex().gap(px(8.)).py(px(3.)).border_b_1().border_color(t.bd).child(cell(c.name.clone(), 200.).font_weight(FontWeight::MEDIUM)).child(cell(c.ty.clone(), 220.).font_family(MONO).text_size(px(12.))).child(cell(if c.nullable { "yes".into() } else { "no".into() }, 60.)).child(cell(c.key.clone(), 60.)).child(cell(c.default.clone().unwrap_or_default(), 140.)).child(cell(format!("{} {}", c.extra, c.comment).trim().to_string(), 260.).text_color(t.mu)) }
                Row::Indexes => title("INDEXES"),
                Row::Index(i) => { let i = &d.indexes[i]; div().flex().gap(px(8.)).py(px(2.)).child(cell(i.name.clone(), 200.)).child(cell(i.columns.join(", "), 300.).font_family(MONO).text_size(px(12.))).child(div().text_color(t.mu).child(if i.unique { "unique" } else { "" })) }
                Row::Keys => title("FOREIGN KEYS"),
                Row::Key(fi) => { let f = &d.fks[fi]; let ((c1, d1), t1) = (place.clone(), f.table.clone());
                    div().flex().gap(px(8.)).py(px(2.)).child(cell(f.columns.join(", "), 200.)).child(div().id(SharedString::from(format!("dbfk-{fi}"))).relative().child(probe(format!("dbfk-{fi}"))).cursor_pointer().text_color(t.blue).hover(|s| s.underline()).child(format!("→ {}.{}", f.table, f.ref_columns.join(", "))).on_click(cx.listener(move |w, _, window, cx| w.db_open_table(&c1, &d1, &t1, None, window, cx)))) }
            };
            div().w_full().pb(px(2.)).child(row).into_any_element()
        }, window, cx);
        // (as wide as its columns: a narrow window scrolls it sideways)
        crate::ui::kit::wide_box("db-structure", 1004., list.size_full().p(px(12.)).text_size(px(13.)))
    }

    /// The results grid: only the rows on screen are drawn; click a cell to select it, double-click to edit (tables).
    fn db_grid(&mut self, t: &Theme, tab: &str, editable: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(x) = self.db.tabs.iter().find(|x| x.id == tab) else { return div().into_any_element() };
        let rows = match &x.rows { None => return div().flex_1().flex().items_center().justify_center().text_color(t.mu).text_size(px(13.)).child(if x.loading { "Loading…" } else { "Run a statement to see its result here" }).into_any_element(),
            Some(Err(e)) => { let (e, conn, id) = (e.clone(), x.conn.clone(), tab.to_string());
                return div().flex_1().p(px(14.)).flex().flex_col().items_start().gap(px(8.)).text_color(t.red).text_size(px(13.)).child(e.clone()).children(self.db_install(t, "db-tab-install", &conn, &e, cx, move |w, _, cx| w.db_reload(&id, cx))).into_any_element() }
            Some(Ok(r)) => r.clone() };
        if rows.cols.is_empty() { return div().flex_1().into_any_element() }
        // column widths from the name and the first rows
        // the type as the table says it (its definition), else a readable name for what the server sent
        let types: Vec<String> = rows.cols.iter().map(|c| x.describe.as_ref().and_then(|d| d.columns.iter().find(|k| k.name == c.name)).map(|k| k.ty.clone()).unwrap_or_else(|| type_name(&c.ty))).collect();
        let widths: Vec<f32> = rows.cols.iter().enumerate().map(|(i, c)| { let longest = rows.rows.iter().take(60).map(|r| r[i].as_ref().map(|s| s.chars().count()).unwrap_or(4)).max().unwrap_or(4);
            let head = c.name.chars().count() as f32 * 7.4 + types[i].chars().count().min(18) as f32 * 6.0 + 30.;
            (longest as f32 * 7.6 + 26.).max(head).clamp(70., 380.) }).collect();
        let total_w: f32 = widths.iter().sum::<f32>() + 56.;
        let order = x.order.clone();
        let tid = tab.to_string();
        let header = div().flex().h(px(30.)).flex_none().border_b_1().border_color(t.bd).bg(t.island2).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD)
            .child(div().w(px(56.)).flex_none())
            .children(rows.cols.iter().enumerate().map(|(i, c)| { let name = c.name.clone(); let tid = tid.clone(); let arrow = match &order { Some((o, desc)) if *o == c.name => if *desc { " ↓" } else { " ↑" }, _ => "" };
                div().id(SharedString::from(format!("dbh-{i}"))).relative().child(probe(format!("dbh-{i}"))).w(px(widths[i])).flex_none().px(px(8.)).flex().items_center().gap(px(4.)).border_r_1().border_color(t.bd).overflow_hidden().whitespace_nowrap()
                    .when(editable, |d| d.cursor_pointer().hover(|s| s.bg(t.hover)).on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == tid) { t.order = match &t.order { Some((o, false)) if *o == name => Some((name.clone(), true)), Some((o, true)) if *o == name => None, _ => Some((name.clone(), false)) }; t.offset = 0; } w.db_reload(&tid, cx); })))
                    .child(div().flex_shrink_0().child(format!("{}{arrow}", c.name))).child(div().min_w_0().overflow_hidden().text_ellipsis().text_color(t.fa).font_weight(FontWeight::NORMAL).text_size(px(10.5)).child(types[i].clone())) }));
        let n = rows.rows.len();
        let tt = *t; let tid2 = tab.to_string(); let widths2 = widths.clone();
        let list = gpui_kit::uniform_list(SharedString::from(format!("db-grid-{tab}")), n, cx.processor(move |w: &mut Workspace, range: std::ops::Range<usize>, _window, cx| {
            let Some(x) = w.db.tabs.iter().find(|x| x.id == tid2) else { return vec![] };
            let Some(Ok(rows)) = x.rows.clone() else { return vec![] };
            let (sel, edits, editing, offset) = (x.sel, x.edits.clone(), x.editing.as_ref().map(|e| (e.0, e.1, e.2.clone())), x.offset);
            range.filter_map(|r| rows.rows.get(r).map(|row| {
                div().flex().h(px(26.)).text_size(px(12.5)).font_family(MONO).border_b_1().border_color(tt.bd).when(r % 2 == 1, |d| d.bg(tt.island2.opacity(0.4)))
                    .child(div().w(px(56.)).flex_none().px(px(6.)).flex().items_center().justify_end().text_color(tt.fa).text_size(px(11.)).child((offset + r as u64 + 1).to_string()))
                    .children(row.iter().enumerate().map(|(c, v)| {
                        let edited = edits.get(&(r, c));
                        let shown = match edited { Some(e) => e.clone(), None => v.clone() };
                        let selected = sel == Some((r, c));
                        let tid3 = tid2.clone(); let tid4 = tid2.clone(); let tid5 = tid2.clone();
                        let cell = div().id(SharedString::from(format!("dbcell-{r}-{c}"))).w(px(widths2[c])).flex_none().px(px(8.)).flex().items_center().overflow_hidden().whitespace_nowrap().border_r_1().border_color(tt.bd)
                            .when(edited.is_some(), |d| d.bg(tt.blue.opacity(0.14))).when(selected, |d| d.border_1().border_color(tt.clay))
                            .on_mouse_down(gpui_kit::MouseButton::Right, cx.listener(move |w, e: &gpui_kit::MouseDownEvent, _, cx| { cx.stop_propagation(); if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == tid5) { t.sel = Some((r, c)); } w.db.menu = Some((tid5.clone(), r, c, e.position)); w.redraw(VIEW, cx); }))
                            .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| {
                                let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == tid3) else { return };
                                t.sel = Some((r, c));
                                // double-click: edit the cell (tables)
                                if e.click_count() >= 2 && editable { let cur = t.edits.get(&(r, c)).cloned().unwrap_or_else(|| t.rows.as_ref().and_then(|x| x.as_ref().ok()).and_then(|x| x.rows.get(r)).and_then(|x| x[c].clone())).unwrap_or_default();
                                    let inp = cx.new(|cx| { let mut s = InputState::new(window, cx); s.set_value(cur, window, cx); s }); inp.update(cx, |s, cx| s.focus(window, cx)); t.editing = Some((r, c, inp)); }
                                w.redraw(VIEW, cx);
                            }));
                        match (&editing, selected) {
                            (Some((er, ec, inp)), _) if *er == r && *ec == c => cell.child(div().flex_1().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| {
                                let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == tid4) else { return };
                                if e.keystroke.key == "escape" { t.editing = None; w.redraw(VIEW, cx); }
                                else if e.keystroke.key == "enter" { if let Some((r, c, inp)) = t.editing.take() { let v = inp.read(cx).value().to_string(); let orig = t.rows.as_ref().and_then(|x| x.as_ref().ok()).and_then(|x| x.rows.get(r)).and_then(|x| x[c].clone()); if Some(v.clone()) != orig { t.edits.insert((r, c), Some(v)); } } w.redraw(VIEW, cx); }
                            })).child(Input::new(inp).xsmall().appearance(false)))
                                // ✕ leaves the edit without keeping it (Esc as well)
                                .child({ let t6 = tid2.clone(); div().id(SharedString::from(format!("dbcell-no-{r}-{c}"))).relative().child(probe(format!("dbcell-no-{r}-{c}"))).cursor_pointer().px(px(4.)).text_color(tt.mu).child("✕").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == t6) { t.editing = None; } w.redraw(VIEW, cx); })) }).into_any_element(),
                            // the selected cell's ⋯: the same menu as a right-click (Copy value, Copy row, Copy all as CSV, Export CSV)
                            _ => { let cell = if selected { let t7 = tid2.clone(); cell.relative().child(div().absolute().right(px(2.)).top(px(2.)).child(div().id(SharedString::from(format!("dbcell-more-{r}-{c}"))).relative().child(probe(format!("dbcell-more-{r}-{c}"))).cursor_pointer().px(px(4.)).rounded(px(4.)).bg(tt.chip).text_color(tt.mu).child("⋯")
                                .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, _, cx| { cx.stop_propagation(); w.db.menu = Some((t7.clone(), r, c, e.position())); w.redraw(OVER, cx); })))) } else { cell };
                                match shown { None => cell.child(div().text_color(tt.fa).italic().child("NULL")).into_any_element(), Some(s) => cell.child(div().overflow_hidden().text_ellipsis().child(s.chars().take(300).collect::<String>())).into_any_element() } }
                        }
                    }))
            })).collect::<Vec<_>>()
        })).flex_1().min_h_0();
        let _ = window;
        div().id(SharedString::from(format!("db-gridwrap-{tab}"))).flex_1().min_h_0().overflow_x_scroll()
            .child(div().w(px(total_w)).min_w_full().h_full().flex().flex_col().child(header).child(list))
            .into_any_element()
    }

    fn db_confirm_card(&self, t: &Theme, cx: &mut Context<Self>) -> Option<AnyElement> {
        let c = self.db.confirm.as_ref()?;
        Some(div().absolute().occlude().inset_0().bg(t.scrim).flex().items_center().justify_center()
            .child(div().w(px(460.)).max_w(gpui_kit::relative(0.9)).p(px(18.)).rounded(px(14.)).bg(t.modal).border_1().border_color(if c.danger { t.red } else { t.bd2 }).shadow_lg().flex().flex_col().gap(px(10.))
                .child(div().font_weight(FontWeight::SEMIBOLD).text_size(px(15.)).child(c.title.clone()))
                .child(div().text_size(px(13.)).text_color(t.mu).child(c.body.clone()))
                .when(!c.sql.is_empty(), |d| d.child(div().p(px(8.)).rounded(px(8.)).bg(t.island2).font_family(MONO).text_size(px(12.)).max_h(px(120.)).overflow_hidden().child(c.sql.clone())))
                .child(div().flex().justify_end().gap(px(8.))
                    .child(div().id("dbq-cancel").relative().child(probe("dbq-cancel")).child(ghost(t).child("Cancel")).on_click(cx.listener(|w, _, _, cx| { w.db_confirm_cancel(); w.redraw(VIEW, cx); })))
                    .when_some(match &c.act { Act::SaveConn(id) => Some(id.clone()), _ => None }, |d, id| d.child(div().id("dbq-commit").relative().child(probe("dbq-commit")).child(primary(t).child("Commit")).on_click(cx.listener(move |w, _, _, cx| w.db_save_after(&id, true, cx)))))
                    .child(div().id("dbq-run").relative().child(probe("dbq-run")).child(div().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).cursor_pointer().bg(if c.danger { t.red } else { t.clay }).text_color(gpui_kit::white()).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(match c.act { Act::Run | Act::RunAll => "Run it", Act::Submit => "Save them", Act::DeleteRec(_) => "Delete it", Act::SaveConn(_) => "Roll back", Act::Quit => "Quit and roll back", Act::Disconnect(_) => "Disconnect and roll back", Act::CloseTab(_) => "Close and roll back" }))
                        .on_click(cx.listener(|w, _, _, cx| { if let Some(c) = w.db.confirm.take() { match c.act {
                            Act::Run => { let conn = w.db.tabs.iter().find(|t| t.id == c.tab).map(|t| t.conn.clone()).unwrap_or_default(); w.db_exec(&c.tab, &conn, c.sql, cx); }
                            Act::SaveConn(id) => w.db_save_after(&id, false, cx),
                            Act::Quit => { w.db.quit_ok = true; cx.quit(); }
                            Act::Submit => w.db_submit_edits_ok(&c.tab, true, cx),
                            Act::Disconnect(id) => w.db_disconnect(&id, cx),
                            Act::CloseTab(tab) => w.db_close_tab(&tab, false, cx),
                            Act::RunAll => w.db_next_in_queue(&c.tab, cx),
                            Act::DeleteRec(k) => w.db_rec_delete(&c.tab, &k, cx),
                        } } })))))
            .into_any_element())
    }

    // ---------------------------------------------------------------- the connection popup
    pub fn db_open_dialog(&mut self, editing: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let c = editing.as_ref().and_then(|id| self.db_conn(id));
        let inp = |v: String, ph: &str, masked: bool, window: &mut Window, cx: &mut Context<Self>| { let ph = ph.to_string(); cx.new(|cx| { let mut s = InputState::new(window, cx).placeholder(ph).masked(masked); s.set_value(v, window, cx); s }) };
        let ssh = c.as_ref().and_then(|c| c.ssh.clone()).unwrap_or_default();
        let d = ConnDlg {
            editing: editing.clone(),
            name: inp(c.as_ref().map(|c| c.name.clone()).unwrap_or_default(), "Name, e.g. Shop · local", false, window, cx),
            host: inp(c.as_ref().map(|c| c.host.clone()).unwrap_or("127.0.0.1".into()), "Host", false, window, cx),
            port: inp(c.as_ref().map(|c| c.port().to_string()).unwrap_or_default(), "Port", false, window, cx),
            user: inp(c.as_ref().map(|c| c.user.clone()).unwrap_or("root".into()), "User", false, window, cx),
            pass: inp(String::new(), if editing.is_some() { "Password (empty: keep the saved one)" } else { "Password" }, true, window, cx),
            database: inp(c.as_ref().map(|c| c.database.clone()).unwrap_or_default(), "Database (empty: choose in the panel)", false, window, cx),
            ssh_host: inp(ssh.host.clone(), "SSH host, or a Host from ~/.ssh/config", false, window, cx),
            ssh_user: inp(ssh.user.clone(), "SSH user (empty: from your config)", false, window, cx),
            ssh_port: inp(if ssh.port == 0 { String::new() } else { ssh.port.to_string() }, "22", false, window, cx),
            ssh_key: inp(ssh.key.clone(), "Private key file, not .pub (empty: your standard keys / agent / config)", false, window, cx),
            ssh_pass: inp(String::new(), if editing.is_some() { "SSH password or key passphrase (empty: keep the saved one)" } else { "SSH password or key passphrase (empty: keys only)" }, true, window, cx),
            shown_engine: None,
            engine: c.as_ref().map(|c| c.engine).unwrap_or_default(), env: c.as_ref().map(|c| c.env).unwrap_or_default(), commit: c.as_ref().and_then(|c| c.auto_commit),
            ssh: c.as_ref().is_some_and(|c| c.ssh.is_some()), allow: c.as_ref().map(|c| c.allow).unwrap_or_default(), global: c.as_ref().is_some_and(|c| c.global), from_here: c.as_ref().is_some_and(|c| c.from_here),
            // (0.9.9) its own way; a new one in a project whose network goes through a machine starts with that machine
            via: match &c { Some(c) => c.via.clone(), None => self.project().and_then(|p| self.net_of(p).1).unwrap_or_default() },
            test: None, testing: false,
            picking: editing.is_none(), pick_q: inp(String::new(), "Search: PostgreSQL, Redis, vector…", false, window, cx),
            flavor: c.as_ref().map(|c| if c.flavor.is_empty() { flavor_of(c.engine).to_string() } else { c.flavor.clone() }).unwrap_or_default(),
            file: inp(c.as_ref().map(|c| c.file.clone()).unwrap_or_default(), "Path of the file, e.g. ~/data/app.db", false, window, cx),
            embed_url: inp(c.as_ref().and_then(|c| c.embed.as_ref()).map(|e| e.url.clone()).unwrap_or_default(), "Embeddings address (OpenAI-compatible), e.g. http://localhost:11434/v1", false, window, cx),
            embed_model: inp(c.as_ref().and_then(|c| c.embed.as_ref()).map(|e| e.model.clone()).unwrap_or_default(), "Model, e.g. nomic-embed-text or text-embedding-3-small", false, window, cx),
            embed_key: inp(String::new(), if editing.is_some() { "Key (empty: keep the saved one)" } else { "Key (empty: none, e.g. Ollama)" }, true, window, cx),
        };
        let picking = d.picking; let q = d.pick_q.clone();
        // Enter in the picker's search: the first match
        self.db.pick_sub = Some(cx.subscribe_in(&q, window, |w: &mut Workspace, st, ev: &gpui_component::input::InputEvent, window, cx| if let gpui_component::input::InputEvent::PressEnter { .. } = ev { let q = st.read(cx).value().to_string(); if let Some(f) = crate::core::db::config::flavors_matching(&q).first() { w.db_pick_type(f.id, window, cx); } }));
        self.db.dlg = Some(d);
        self.open_overlay("dbconn", window, cx);
        if picking { q.update(cx, |s, cx| s.focus(window, cx)); }
    }
    fn db_dlg_conn(&self, cx: &gpui_kit::App) -> Option<DbConn> {
        let d = self.db.dlg.as_ref()?;
        let v = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        // (review 0.14.0) a password typed inside a connection string never stays in it (it goes to the Keychain)
        let v = |e: &Entity<InputState>| { let x = v(e); if std::ptr::eq(e, &d.host) { crate::core::db::config::split_url_password(&x).0 } else { x } };
        let name = v(&d.name);
        let ssh = d.ssh.then(|| crate::core::db::tunnel::Ssh { host: v(&d.ssh_host), user: v(&d.ssh_user), port: v(&d.ssh_port).parse().unwrap_or(0), key: v(&d.ssh_key) });
        { let here = self.project().is_none_or(|p| !crate::core::remote::is_remote(&p.root)) || d.from_here; Some(DbConn { id: d.editing.clone().unwrap_or_else(|| format!("db{}", crate::core::store::uid())), name: if !name.is_empty() { name } else if d.engine.form() == crate::core::db::config::Form::File { std::path::Path::new(&v(&d.file)).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default() } else if v(&d.host).is_empty() { format!("{} · {}", d.engine.label(), d.env.label()) } else { format!("{} · {}", v(&d.host).trim_start_matches("https://").trim_start_matches("http://"), d.env.label()) }, engine: d.engine, host: v(&d.host), port: v(&d.port).parse().unwrap_or(0), user: v(&d.user), database: v(&d.database), ssh, env: d.env, auto_commit: d.commit, allow: d.allow, from_here: d.from_here, global: d.global, hidden: d.editing.as_ref().and_then(|id| self.db_conn(id)).map(|c| c.hidden).unwrap_or_default(), session: None, schema: None, flavor: d.flavor.clone(), file: if d.engine.form() == crate::core::db::config::Form::File { v(&d.file) } else { String::new() },
            embed: if d.engine.group() == crate::core::db::config::Group::Vector && !v(&d.embed_url).is_empty() { Some(crate::core::db::config::Embed { url: v(&d.embed_url), model: v(&d.embed_model) }) } else { None },
            // (0.10.0) with SSH, `via` is the machine SSH goes through; a connection that opens on another machine never
            // keeps a hidden machine (its choices are not shown there)
            via: if here { d.via.clone() } else { String::new() }, via_name: if here { self.saved.settings.remote_macs.iter().find(|m| m.id == d.via).map(|m| m.name.clone()).unwrap_or_default() } else { String::new() } }) }
    }
    /// The password typed, else one written inside the connection string (review 0.14.0).
    fn db_dlg_pass(&self, cx: &gpui_kit::App) -> String {
        let Some(d) = self.db.dlg.as_ref() else { return String::new() };
        let typed = d.pass.read(cx).value().to_string();
        if !typed.is_empty() { return typed }
        crate::core::db::config::split_url_password(d.host.read(cx).value().trim()).1.unwrap_or_default()
    }
    fn db_dlg_test(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.db_dlg_conn(cx) else { return };
        let pass = self.db_dlg_pass(cx);
        let ssh_pass = self.db.dlg.as_ref().filter(|d| d.ssh).map(|d| d.ssh_pass.read(cx).value().to_string()).unwrap_or_default();
        // editing with the SSH password left empty: the saved one is used
        let saved_ssh = cfg.id.clone();
        if let Some(d) = self.db.dlg.as_mut() { d.testing = true; d.test = None; }
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        // a test connects with what is typed (a fresh connection, closed after)
        let mut tcfg = cfg; tcfg.id = format!("test{}", crate::core::store::uid());
        let id = tcfg.id.clone();
        let remote = crate::core::db::ops::runs_remote(&root, &tcfg);
        if remote {
            let (r2, c2) = (root.clone(), tcfg.clone());
            std::thread::spawn(move || { let _ = crate::core::db::ops::call_there(&r2, &c2, &DbOp::SetPassword { password: pass });
                if !ssh_pass.is_empty() { let _ = crate::core::db::ops::call_there(&r2, &c2, &DbOp::SetSshPassword { password: ssh_pass }); }
                let r = crate::core::db::ops::call_there(&r2, &c2, &DbOp::Connect);
                let _ = crate::core::db::ops::call_there(&r2, &c2, &DbOp::Disconnect); let _ = crate::core::db::ops::call_there(&r2, &c2, &DbOp::SetPassword { password: String::new() }); let _ = crate::core::db::ops::call_there(&r2, &c2, &DbOp::SetSshPassword { password: String::new() });
                crate::core::remote::emit_db("test".into(), r); });
        } else {
            let sk = format!("{id}#ssh");
            let typed = if !ssh_pass.is_empty() { Some(ssh_pass) } else { crate::core::db::keychain::get(&format!("{saved_ssh}#ssh")) };
            if let Some(p) = typed { let _ = crate::core::db::keychain::set(&sk, &p); }
            crate::core::remote::rt().spawn(async move {
                // (0.15.0) its type set up first (the step shows where "Testing…" was), as Connect does
                let r = match crate::core::db::setup::progress(tcfg.engine) { Ok(Some(s)) => Ok(serde_json::json!({"setup": s})), Err(e) => Err(e), Ok(None) => match crate::core::db::service::connect(tcfg, pass).await { Ok(o) => { let l = o.db.lock().await.databases().await; drop(o); crate::core::db::service::disconnect(&id).await; l.map(|v| serde_json::json!({"databases": v})) } Err(e) => Err(e) } };
                crate::core::db::keychain::remove(&sk);
                crate::core::remote::emit_db("test".into(), r);
            });
        }
        self.redraw(OVER, cx);
    }
    /// Developer hook (TERN_OPEN_SCREEN=db:addsave): fill the popup with the test database and press Save.
    pub fn db_dlg_fill_test(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(d) = self.db.dlg.as_ref() else { return };
        let (n, h, p, pw, db) = (d.name.clone(), d.host.clone(), d.port.clone(), d.pass.clone(), d.database.clone());
        n.update(cx, |s, cx| s.set_value("Hook test", window, cx)); h.update(cx, |s, cx| s.set_value("127.0.0.1", window, cx)); p.update(cx, |s, cx| s.set_value("33099", window, cx)); pw.update(cx, |s, cx| s.set_value("tern-test-pw", window, cx)); db.update(cx, |s, cx| s.set_value("shop", window, cx));
        self.db_dlg_save(cx);
    }
    /// (0.11.1) Where a connection is kept, in words: on which machine, for which project or every project.
    #[cfg(test)] pub fn db_kept_words_pub(&self, global: bool, from_here: bool) -> String { self.db_kept_words(global, from_here) }
    fn db_kept_words(&self, global: bool, from_here: bool) -> String {
        let Some(p) = self.project() else { return String::new() };
        let remote = crate::core::remote::is_remote(&p.root);
        let mine = global && from_here;
        let machine = if remote && !mine { self.machine_name(&p.root) } else { "this device".to_string() };
        format!("Kept on {machine} · {}", if global { "every project".to_string() } else { format!("project {}", p.name) })
    }
    /// (0.11.1) A copy of a connection kept on another machine, kept on this device for every project here (its
    /// password is not copied: it is typed again here, it stays in that machine's Keychain).
    fn db_dlg_copy_here(&mut self, cx: &mut Context<Self>) {
        let Some(mut cfg) = self.db_dlg_conn(cx) else { return };
        cfg.id = format!("db{}", crate::core::store::uid());
        cfg.global = true; cfg.from_here = true;
        if !cfg.name.ends_with(" (copy)") { cfg.name = format!("{} (copy)", cfg.name); }
        let name = cfg.name.clone();
        self.db_store_edit(false, serde_json::json!({"op": "put", "conn": cfg, "folder": Value::Null}));
        self.db.dlg = None; self.overlay = None; self.persist();
        self.flash(&format!("Copied to this device as \"{name}\" (every project here): type its password once in it"), cx);
        cx.notify();
    }
    /// What waits for Commit on a connection, in every session of it (a session, how many).
    fn db_waits(&self, conn: &str) -> Vec<(String, u32)> { let mut v: Vec<_> = self.db.tx.iter().filter(|(k, x)| x.1 > 0 && (*k == conn || k.starts_with(&format!("{conn}#")))).map(|(k, x)| (k.clone(), x.1)).collect(); v.sort(); v }
    /// The question before an edited connection is saved, answered: its changes are committed (then it is saved, unless one
    /// fails) or rolled back.
    fn db_save_after(&mut self, conn: &str, keep: bool, cx: &mut Context<Self>) {
        self.db.confirm = None; let waits = self.db_waits(conn);
        if keep { self.db.save_after = Some(conn.to_string()); for (k, _) in waits { self.db_commit(&k, true, cx); } return }
        for (k, _) in waits { if let Some(c) = self.db_key_cfg(&k) { self.db_let_go(c); } }
        self.db_dlg_save(cx);
    }
    fn db_dlg_save(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.db_dlg_conn(cx) else { return };
        self.db.save_after = None;
        match cfg.engine.form() {
            crate::core::db::config::Form::File if cfg.file.is_empty() => { self.flash("A file is needed", cx); return }
            crate::core::db::config::Form::Server if cfg.host.is_empty() => { self.flash("A host is needed", cx); return }
            crate::core::db::config::Form::Address if cfg.host.is_empty() && cfg.engine != Engine::Pinecone => { self.flash("An address is needed", cx); return }
            _ => {}
        }
        // (0.18.1) it opens again with what was changed: changes that wait on it are asked about first
        let n: u32 = self.db_waits(&cfg.id).iter().map(|x| x.1).sum();
        if n > 0 {
            self.db.confirm = Some(Confirm { title: format!("{n} change{} not committed", if n == 1 { "" } else { "s" }), body: format!("{} opens again when it is saved.", cfg.name), tab: String::new(), sql: String::new(), danger: true, act: Act::SaveConn(cfg.id) });
            self.redraw(VIEW.and(OVER), cx); return
        }
        let pass = self.db_dlg_pass(cx);
        let editing = self.db.dlg.as_ref().and_then(|d| d.editing.clone());
        // where it is kept: the Mac that owns the folder (for a remote project, the other Mac), in this folder or in every
        // project; this Mac's own global connections stay on this Mac
        let place = self.project().map(|p| db_where(&p.root)).unwrap_or(None);
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        let mine = self.db.store.global.iter().any(|c| c.id == cfg.id) || (cfg.global && cfg.from_here);
        match place {
            Some((_, path)) if !mine => { self.db_store_edit(false, serde_json::json!({"op": "remove", "id": cfg.id})); self.db_store_edit(true, serde_json::json!({"op": "put", "conn": cfg, "folder": if cfg.global { Value::Null } else { Value::from(path) }})); }
            _ => self.db_store_edit(false, serde_json::json!({"op": "put", "conn": cfg, "folder": if cfg.global { Value::Null } else { Value::from(root) }})),
        }
        // the password, in the Keychain of the Mac that connects (kept as it was when left empty while editing)
        if !pass.is_empty() || editing.is_none() { self.db_req("setpw".into(), &cfg.id, DbOp::SetPassword { password: pass }); }
        // the SSH password / passphrase: kept as it was when left empty while editing; removed when SSH is off
        let ssh_pass = self.db.dlg.as_ref().map(|d| d.ssh_pass.read(cx).value().to_string()).unwrap_or_default();
        if cfg.ssh.is_none() { if editing.is_some() { self.db_req("setpw".into(), &cfg.id, DbOp::SetSshPassword { password: String::new() }); } }
        else if !ssh_pass.is_empty() { self.db_req("setpw".into(), &cfg.id, DbOp::SetSshPassword { password: ssh_pass }); }
        // (0.14.0) a vector database's embedding key, in the Keychain of the machine that connects
        let ek = self.db.dlg.as_ref().map(|d| d.embed_key.read(cx).value().to_string()).unwrap_or_default();
        if cfg.embed.is_none() { if editing.is_some() { self.db_req("setpw".into(), &cfg.id, DbOp::SetEmbedKey { key: String::new() }); } }
        else if !ek.is_empty() { self.db_req("setpw".into(), &cfg.id, DbOp::SetEmbedKey { key: ek }); }
        // settings changed: the next request reconnects with them, a console's too (what waited was asked about above)
        self.db_sessions_end(&cfg.id, "disc".into());
        self.db.databases.remove(&cfg.id); self.db.expanded.remove(&cfg.id);
        self.db.dlg = None; self.overlay = None; self.persist();
        self.flash(&format!("Saved {}", cfg.name), cx);
        cx.notify();
    }
    fn db_dlg_delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.db.dlg.as_ref().and_then(|d| d.editing.clone()) else { return };
        self.db_req("setpw".into(), &id, DbOp::SetPassword { password: String::new() });
        self.db_req("setpw".into(), &id, DbOp::SetEmbedKey { key: String::new() });
        self.db_req("disc".into(), &id, DbOp::Disconnect);
        self.db_store_edit(false, serde_json::json!({"op": "remove", "id": id}));
        if self.project().is_some_and(|p| db_where(&p.root).is_some()) { self.db_store_edit(true, serde_json::json!({"op": "remove", "id": id})); }
        self.db.tabs.retain(|t| t.conn != id); self.db.active = self.db.tabs.last().map(|t| t.id.clone());
        self.db.dlg = None; self.overlay = None; self.persist(); self.flash("Connection removed (and its password)", cx); cx.notify();
    }

    /// (0.14.0) A type picked in the picker: its form shows.
    pub fn db_pick_type(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(f) = crate::core::db::config::flavor(id) else { return };
        // the keyboard goes on to the first field (the search box is gone)
        if let Some(d) = self.db.dlg.as_mut() { d.engine = f.engine; d.flavor = f.id.to_string(); d.picking = false; d.shown_engine = None; let n = d.name.clone(); n.update(cx, |s, cx| s.focus(window, cx)); }
        self.redraw(OVER, cx);
    }
    /// (0.14.0) A SQLite file chosen with the system's panel (a connection that opens on this device).
    fn db_dlg_choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(gpui_kit::PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Choose".into()) });
        cx.spawn_in(window, async move |w, cx| { if let Ok(Ok(Some(p))) = rx.await { if let Some(p) = p.first() { let s = p.to_string_lossy().to_string(); let _ = w.update_in(cx, |w, window, cx| { if let Some(f) = w.db.dlg.as_ref().map(|d| d.file.clone()) { f.update(cx, |x, cx| x.set_value(s, window, cx)); } w.redraw(OVER, cx); }); } } }).detach();
    }
    /// (0.14.0) The type picker: a search box, the often used on top,
    /// then every type by group; a tap or Enter (the first match) picks it.
    fn db_picker_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        use crate::core::db::config::{flavors_matching, Group, FLAVORS};
        let Some(d) = self.db.dlg.as_ref() else { return div().into_any_element() };
        let q = d.pick_q.read(cx).value().to_string(); let input = d.pick_q.clone(); let editing = d.editing.is_some();
        let tile = |f: &'static crate::core::db::config::Flavor, cx: &mut Context<Self>| { let (ini, col) = brand(f.id); let id = f.id;
            div().id(SharedString::from(format!("dbtype-{id}"))).relative().child(probe(format!("dbtype-{id}"))).cursor_pointer().w(px(180.)).h(px(44.)).px(px(10.)).flex().items_center().gap(px(9.)).rounded(px(9.)).border_1().border_color(t.bd).bg(t.chip).hover(|s| s.bg(t.hover).border_color(t.bd2))
                .child(div().size(px(26.)).flex_none().rounded(px(7.)).bg(col).flex().items_center().justify_center().text_size(px(11.)).font_weight(FontWeight::BOLD).text_color(gpui_kit::white()).child(ini))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).overflow_hidden().whitespace_nowrap().text_ellipsis().child(f.label))
                    .when(!f.note.is_empty(), |d| d.child(div().text_size(px(11.)).text_color(t.fa).overflow_hidden().whitespace_nowrap().text_ellipsis().child(f.note))))
                .on_click(cx.listener(move |w, _, window, cx| w.db_pick_type(id, window, cx))) };
        let head = |s: &str| div().pt(px(10.)).pb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child(s.to_string());
        let mut body: Vec<AnyElement> = vec![];
        if q.trim().is_empty() {
            body.push(head("POPULAR").into_any_element());
            body.push(div().flex().flex_wrap().gap(px(8.)).children(FLAVORS.iter().filter(|f| f.top).map(|f| tile(f, cx).into_any_element()).collect::<Vec<_>>()).into_any_element());
            // (each type once: the popular ones are not repeated in their group)
            for g in Group::ALL { let list: Vec<AnyElement> = FLAVORS.iter().filter(|f| f.group == g && !f.top).map(|f| tile(f, cx).into_any_element()).collect(); if list.is_empty() { continue }
                body.push(head(&g.label().to_uppercase()).into_any_element()); body.push(div().flex().flex_wrap().gap(px(8.)).children(list).into_any_element()); }
        } else {
            let list = flavors_matching(&q);
            if list.is_empty() { body.push(div().py(px(20.)).text_color(t.mu).text_size(px(13.)).child(format!("No database type matches “{}”.", q.trim())).into_any_element()); }
            else { body.push(div().pt(px(8.)).flex().flex_wrap().gap(px(8.)).children(list.into_iter().map(|f| tile(f, cx).into_any_element()).collect::<Vec<_>>()).into_any_element()); }
        }
        div().w(fit_w(640.)).max_h(crate::ui::overlays::ov_max(680.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(50.)).flex_none().flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("database", 16., t.blue)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(if editing { "Change the type" } else { "Add a database connection" })).child(kbd(t, "esc")))
            .child(div().flex_none().px(px(18.)).pt(px(12.)).child(Input::new(&input)))
            .child(div().id("dbpick-body").flex_1().min_h_0().overflow_y_scroll().px(px(18.)).pb(px(16.)).flex().flex_col().children(body))
            .when(editing, |d| d.child(div().flex_none().flex().justify_end().px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd).child(div().id("dbpick-back").relative().child(probe("dbpick-back")).child(ghost(t).child("Back")).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { d.picking = false; } w.redraw(OVER, cx); })))))
            .into_any_element()
    }
    pub fn db_dialog_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.db.dlg.as_ref().is_some_and(|d| d.picking) { return self.db_picker_view(t, cx) }
        // another engine chosen: its default port (unless one was typed) and what its fields mean
        if let Some(d) = self.db.dlg.as_mut() { if d.shown_engine != Some(d.engine) {
            let old = d.shown_engine.map(|e| e.default_port().to_string());
            let cur = d.port.read(cx).value().to_string();
            let fport = crate::core::db::config::flavor(&d.flavor).filter(|f| f.engine == d.engine).map(|f| f.port).unwrap_or(d.engine.default_port());
            if cur.is_empty() || Some(cur.clone()) == old || d.editing.is_none() { let p = if fport == 0 { String::new() } else { fport.to_string() }; d.port.update(cx, |s, cx| s.set_value(p, window, cx)); }
            let hint = match d.engine { Engine::Postgres => "Database (empty: postgres)", Engine::Oracle => "Service name, e.g. ORCLPDB1 (Oracle Free: FREEPDB1)", Engine::Mssql => "Database (empty: master)",
                Engine::Redis | Engine::Valkey => "Database number (empty: 0)", Engine::Mongodb => "Database (also where the user is defined; empty: admin)",
                Engine::Influxdb => "Database or bucket (empty: choose in the panel)", Engine::Chroma => "Database (empty: default_database)", Engine::Milvus => "Database (empty: default)", _ => "Database (empty: choose in the panel)" };
            d.database.update(cx, |s, cx| s.set_placeholder(hint, window, cx));
            let host_hint = match d.engine { Engine::Mongodb => "Host, or a mongodb:// / mongodb+srv:// string", Engine::Redis | Engine::Valkey => "Host, or a redis:// / rediss:// address", Engine::Pinecone => "Address (empty: Pinecone's cloud)",
                e if e.form() == crate::core::db::config::Form::Address => match e { Engine::Influxdb => "Address, e.g. http://localhost:8086 (InfluxDB 3: :8181)", Engine::Qdrant => "Address, e.g. http://localhost:6333", Engine::Chroma => "Address, e.g. http://localhost:8000", Engine::Weaviate => "Address, e.g. http://localhost:8080", _ => "Address, e.g. http://localhost:19530" },
                _ => "Host" };
            d.host.update(cx, |s, cx| s.set_placeholder(host_hint, window, cx));
            let user_hint = match d.engine { Engine::Redis | Engine::Valkey => "User (ACL; empty: default)", Engine::Influxdb => "Organization (InfluxDB 2; empty for 1 and 3)", Engine::Milvus => "User (empty: the key is a token)", Engine::Mssql => "User (SQL login)", _ => "User" };
            d.user.update(cx, |s, cx| s.set_placeholder(user_hint, window, cx));
            let pass_hint = match d.engine.form() { crate::core::db::config::Form::Address => if d.editing.is_some() { "API key or token (empty: keep the saved one)" } else { "API key or token (empty: none)" }, _ => if d.editing.is_some() { "Password (empty: keep the saved one)" } else { "Password" } };
            d.pass.update(cx, |s, cx| s.set_placeholder(pass_hint, window, cx));
            // a new connection: what the type usually has
            if d.editing.is_none() {
                let host = d.host.read(cx).value().to_string();
                let new_host = match d.engine.form() { crate::core::db::config::Form::Address => if host.is_empty() || host == "127.0.0.1" || host.starts_with("http://localhost:") { if d.engine == Engine::Pinecone { String::new() } else { format!("http://localhost:{fport}") } } else { host.clone() }, _ => if host.is_empty() || host.starts_with("http://localhost:") { "127.0.0.1".into() } else { host.clone() } };
                if new_host != host { d.host.update(cx, |s, cx| s.set_value(new_host, window, cx)); }
                let user = d.user.read(cx).value().to_string();
                if ["", "root", "postgres", "sa"].contains(&user.as_str()) { let u = match d.engine { Engine::Mariadb | Engine::Mysql => "root", Engine::Postgres => "postgres", Engine::Mssql => "sa", _ => "" }; if u != user { d.user.update(cx, |s, cx| s.set_value(u, window, cx)); } }
            }
            d.shown_engine = Some(d.engine);
        } }
        let Some(d) = self.db.dlg.as_ref() else { return div().into_any_element() };
        let remote_project = self.project().is_some_and(|p| crate::core::remote::is_remote(&p.root));
        let lab = |s: &str| div().w(px(130.)).flex_none().text_size(px(13.)).text_color(t.mu).child(s.to_string());
        let line = |l: &str, el: AnyElement| div().flex().flex_wrap().items_center().gap(px(10.)).py(px(4.)).child(lab(l)).child(div().flex_1().min_w(px(200.)).child(el));
        macro_rules! seg { ($id:expr, $opts:expr, $cur:expr, $set:expr) => {{ let mut s = div().flex().flex_wrap().p(px(2.)).rounded(px(8.)).bg(t.island2);
            for (v, l, ok) in $opts { let on = $cur == v; s = s.child(div().id(SharedString::from(format!("{}-{}", $id, l))).relative().child(probe(format!("{}-{}", $id, l))).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(if ok { t.mu } else { t.fa }))
                .child(l.to_string()).on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { let f: &dyn Fn(&mut ConnDlg) = &|d: &mut ConnDlg| { let set: &dyn Fn(&mut ConnDlg, _) = &$set; set(d, v); }; f(d); } w.redraw(OVER, cx); }))); }
            s.into_any_element() }} }
        let (ssh, from_here) = (d.ssh, d.from_here);
        let here_conn = self.project().is_none_or(|p| !crate::core::remote::is_remote(&p.root)) || from_here;
        // (0.11.3) the dropdowns of Connect and SSH goes (made first: the rows below borrow the window's context)
        let connect_dd: AnyElement = { let via = self.db.dlg.as_ref().map(|d| d.via.clone()).unwrap_or_default();
            let here = here_conn;
            let mut items = vec![crate::ui::dropdown::item("direct", "Directly"), crate::ui::dropdown::item("ssh", "Through SSH")];
            // (0.10.0) with SSH on, the machine is chosen once: in SSH goes
            if here && !ssh { for m in &self.saved.settings.remote_macs { items.push(crate::ui::dropdown::item(format!("m:{}", m.id), format!("Through {}", m.name))); } }
            let sel = if ssh { "ssh".to_string() } else if via.is_empty() { "direct".to_string() } else { format!("m:{via}") };
            self.dropdown(t, "dbconnect", &sel, items, "Directly", cx, |w, v, cx| { if let Some(d) = w.db.dlg.as_mut() { match v.as_str() { "direct" => { d.ssh = false; d.via.clear(); } "ssh" => { d.ssh = true; d.via.clear(); } m => { d.ssh = false; d.via = m.trim_start_matches("m:").to_string(); } } } w.redraw(OVER, cx); }) };
        let ssh_dd: Option<AnyElement> = (ssh && here_conn && !self.saved.settings.remote_macs.is_empty()).then(|| { let via = self.db.dlg.as_ref().map(|d| d.via.clone()).unwrap_or_default();
            let mut items = vec![crate::ui::dropdown::item("", "Directly")];
            for m in &self.saved.settings.remote_macs { items.push(crate::ui::dropdown::item(m.id.clone(), format!("Through {}", m.name))); }
            self.dropdown(t, "dbsshvia", &via, items, "Directly", cx, |w, v, cx| { if let Some(d) = w.db.dlg.as_mut() { d.via = v; } w.redraw(OVER, cx); }) });
        let sw = |id: &str, on: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().w(px(34.)).h(px(20.)).rounded(px(10.)).bg(if on { t.green } else { t.bd2 }).flex().items_center().px(px(2.)).when(on, |d| d.justify_end()).child(div().size(px(16.)).rounded(px(8.)).bg(gpui_kit::white()));
        let allow = d.allow;
        let ok_sw = |id: &'static str, label: &'static str, on: bool, f: fn(&mut crate::core::db::config::Allow)| div().flex().items_center().gap(px(8.)).child(sw(id, on).on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { f(&mut d.allow); } w.redraw(OVER, cx); }))).child(div().text_size(px(13.)).child(label));
        let test = d.test.clone(); let testing = d.testing; let editing = d.editing.is_some();
        let (name, host, port, user, pass, database) = (d.name.clone(), d.host.clone(), d.port.clone(), d.user.clone(), d.pass.clone(), d.database.clone());
        let (file, eurl, emodel, ekey) = (d.file.clone(), d.embed_url.clone(), d.embed_model.clone(), d.embed_key.clone());
        let flavor_id = if d.flavor.is_empty() { flavor_of(d.engine).to_string() } else { d.flavor.clone() };
        use crate::core::db::config::{Form, Group};
        let form = d.engine.form(); let group = d.engine.group();
        let (sh, su, sp, sk, spw) = (d.ssh_host.clone(), d.ssh_user.clone(), d.ssh_port.clone(), d.ssh_key.clone(), d.ssh_pass.clone());
        let there = self.project().map(|p| self.machine_name(&p.root)).unwrap_or_default();
        let (engine, env, commit, ssh, global, from_here) = (d.engine, d.env, d.commit, d.ssh, d.global, d.from_here);
        div().w(fit_w(640.)).max_h(crate::ui::overlays::ov_max(680.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(50.)).flex_none().flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("database", 16., t.blue)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(if editing { "Edit connection" } else { "Add a database connection" })).child(kbd(t, "esc")))
            .child(div().id("dbdlg-body").flex_1().min_h_0().overflow_y_scroll().px(px(18.)).py(px(10.)).flex().flex_col()
                // (0.11.1) where it opens, first (it decides how it can reach the database below); a choice, not a switch
                .when(remote_project, |d| d.child(line("Opens on", { let pick = |id: &str, label: String, on: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).text_size(px(12.5)).when(on, |d| d.bg(t.clay).text_color(t.on_clay)).when(!on, |d| d.bg(t.chip).hover(|s| s.bg(t.hover))).child(label);
                    div().flex().flex_wrap().gap(px(6.))
                        .child(pick("dbopen-there", there.clone(), !from_here).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { d.from_here = false; d.via.clear(); } w.redraw(OVER, cx); })))
                        .child(pick("dbopen-here", "This device".into(), from_here).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { d.from_here = true; } w.redraw(OVER, cx); })))
                        .into_any_element() })))
                // (0.11.1) where it is kept
                .child(div().relative().child(probe("dbdlg-kept")).pl(px(140.)).pb(px(6.)).text_size(px(12.)).text_color(t.fa).child(self.db_kept_words(global, from_here)))
                // (0.14.0) the type picked (the picker's tile), with Change to pick another
                .child(line("Type", { let (ini, col) = brand(&flavor_id); let label = crate::core::db::config::flavor(&flavor_id).filter(|f| f.engine == engine).map(|f| f.label).unwrap_or(engine.label());
                    div().flex().items_center().gap(px(8.)).child(div().size(px(22.)).flex_none().rounded(px(6.)).bg(col).flex().items_center().justify_center().text_size(px(10.5)).font_weight(FontWeight::BOLD).text_color(gpui_kit::white()).child(ini))
                        .child(div().text_size(px(13.5)).font_weight(FontWeight::SEMIBOLD).child(label))
                        .when(label != engine.label(), |d| d.child(div().text_size(px(12.)).text_color(t.fa).child(format!("through {}", engine.label()))))
                        .child(div().id("dbdlg-type").relative().child(probe("dbdlg-type")).child(ghost(t).h(px(24.)).child("Change")).on_click(cx.listener(|w, _, window, cx| { if let Some(d) = w.db.dlg.as_mut() { d.picking = true; let q = d.pick_q.clone(); q.update(cx, |s, cx| { s.set_value("", window, cx); s.focus(window, cx); }); } w.redraw(OVER, cx); })))
                        .into_any_element() }))
                .when(engine == Engine::Oracle, |d| d.child(div().pl(px(140.)).pb(px(4.)).text_size(px(12.)).text_color(t.fa).child(if remote_project && !from_here { format!("Oracle uses Oracle's free Instant Client: the first connection downloads it on {there} (49 MB from oracle.com, checked to be signed by Oracle).") } else if crate::core::db::ora::client_installed() { "Oracle's Instant Client is ready here.".to_string() } else { format!("Oracle uses Oracle's free Instant Client: the first connection downloads it (49 MB from oracle.com, checked to be signed by Oracle) into {}.", crate::core::db::ora::client_dir().display()) })))
                .child(line("Name", Input::new(&name).small().into_any_element()))
                // (0.14.0) only that type's fields: a server's host and port, a file, or an address and its key
                .when(form == Form::Server, |d| d.child(line("Host · port", div().flex().gap(px(6.)).child(div().flex_1().min_w_0().child(Input::new(&host).small())).child(div().w(px(80.)).child(Input::new(&port).small())).into_any_element()))
                    .child(line("User", Input::new(&user).small().into_any_element()))
                    .child(line("Password", Input::new(&pass).small().into_any_element()))
                    .child(line("Database", Input::new(&database).small().into_any_element())))
                .when(form == Form::File, |d| d.child(line("File", div().flex().gap(px(6.)).child(div().flex_1().min_w_0().child(Input::new(&file).small()))
                        .when(here_conn, |d| d.child(div().id("dbdlg-file").relative().child(probe("dbdlg-file")).child(ghost(t).child("Choose…")).on_click(cx.listener(|w, _, window, cx| w.db_dlg_choose_file(window, cx)))))
                        .into_any_element()))
                    .child(div().pl(px(140.)).pb(px(4.)).text_size(px(12.)).text_color(t.fa).child(if here_conn { "On this device. A new name in an existing folder makes a new database." } else { "A path on the project's machine (it opens there)." })))
                .when(form == Form::Address, |d| d.child(line("Address", Input::new(&host).small().into_any_element()))
                    .child(line(if engine == Engine::Influxdb { "Token" } else { "API key" }, Input::new(&pass).small().into_any_element()))
                    .when(matches!(engine, Engine::Influxdb | Engine::Milvus), |d| d.child(line(if engine == Engine::Influxdb { "Organization" } else { "User" }, Input::new(&user).small().into_any_element())))
                    .when(matches!(engine, Engine::Influxdb | Engine::Chroma | Engine::Milvus), |d| d.child(line("Database", Input::new(&database).small().into_any_element()))))
                // (0.14.0) a vector database: how a text becomes a vector for a similarity search (the model that filled it)
                .when(group == Group::Vector, |d| d.child(div().mt(px(8.)).mb(px(2.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("TEXT SEARCH (EMBEDDING)"))
                    .child(line("Address", Input::new(&eurl).small().into_any_element()))
                    .child(line("Model", Input::new(&emodel).small().into_any_element()))
                    .child(line("Key", Input::new(&ekey).small().into_any_element()))
                    .child(div().pl(px(140.)).pb(px(4.)).text_size(px(12.)).text_color(t.fa).child("The model that made the vectors. Empty: the database's own, if it has one.")))
                // (0.9.9) how it connects: directly, through SSH, or through a Tern machine (the database as that machine reaches it)
                // (0.11.3) one dropdown: Directly, Through SSH, and each of your machines (a list that grows)
                .when(form != Form::File, |d| d.child(line("Connect", connect_dd)))
                .when(!ssh && self.db.dlg.as_ref().is_some_and(|d| !d.via.is_empty()), |d| d.child(div().pl(px(140.)).text_size(px(12.)).text_color(t.fa).child("Host and port as that machine reaches it.")))
                // (0.10.0) SSH itself through one of your machines (a jump host): for a server only that machine reaches
                .when_some(ssh_dd, |d, x| d.child(line("SSH goes", x)))
                .when(ssh && form != Form::File, |d| d.child(line("SSH host", Input::new(&sh).small().into_any_element())).child(line("SSH user · port", div().flex().gap(px(6.)).child(div().flex_1().min_w_0().child(Input::new(&su).small())).child(div().w(px(80.)).child(Input::new(&sp).small())).into_any_element())).child(line("SSH password", Input::new(&spw).small().into_any_element())).child(line("SSH key", Input::new(&sk).small().into_any_element()))
                    .child(div().pl(px(140.)).text_size(px(12.)).text_color(t.fa).child(format!("Host and port as the SSH server sees it (often 127.0.0.1 : {}).", crate::core::db::config::flavor(&flavor_id).filter(|f| f.engine == engine).map(|f| f.port).unwrap_or(engine.default_port())))))
                .child(line("Environment", seg!("dbenv", [(Env::Local, "local", true), (Env::Dev, "dev", true), (Env::Staging, "staging", true), (Env::Prod, "prod", true)], env, |d: &mut ConnDlg, v| d.env = v)))
                .child(line("Commit", seg!("dbcm", [(None, "By environment", true), (Some(true), "Auto", true), (Some(false), "Manual", true)], commit, |d: &mut ConnDlg, v| d.commit = v)))
                .child(div().pl(px(140.)).pb(px(4.)).text_size(px(12.)).text_color(t.fa).child(format!("Now: {} commit{}{}", if commit.unwrap_or(env.auto_commit()) { "auto" } else { "manual" }, if matches!(env, Env::Staging | Env::Prod) { " · Claude's changes always wait for your Commit here" } else { "" }, if engine.transactional() { "" } else { " · no transactions here: a change waiting for Commit waits in Tern and runs at Commit" })))
                .child(div().mt(px(8.)).mb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("WHAT CLAUDE MAY DO HERE"))
                .child(div().flex().flex_wrap().gap(px(16.)).py(px(4.))
                    .child(ok_sw("dba-schema", "See the schema", allow.schema, |a| a.schema = !a.schema))
                    .child(ok_sw("dba-read", "Read data", allow.read, |a| a.read = !a.read))
                    )
                // changes: not at all, asked each time, or without asking (on staging and prod they still wait for Commit)
                .child({ let mode = |on: bool, auto: bool| if !on { 0 } else if auto { 2 } else { 1 };
                    let three = |id: &'static str, label: &'static str, cur: u8, set: fn(&mut crate::core::db::config::Allow, u8)| {
                        let mut s = div().flex().p(px(2.)).rounded(px(8.)).bg(t.island2);
                        for (v, l) in [(0u8, "Off"), (1, "Ask"), (2, "Auto")] { let on = cur == v;
                            s = s.child(div().id(SharedString::from(format!("{id}-{l}"))).relative().child(probe(format!("{id}-{l}"))).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l)
                                .on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { set(&mut d.allow, v); } w.redraw(OVER, cx); }))); }
                        div().flex().items_center().gap(px(10.)).py(px(3.)).child(div().w(px(170.)).text_size(px(13.)).child(label)).child(s) };
                    div().flex().flex_col()
                        .child(three("dba-write", "Change data", mode(allow.write, allow.write_auto), |a, v| { a.write = v > 0; a.write_auto = v == 2; }))
                        .child(three("dba-ddl", "Change the schema", mode(allow.ddl, allow.ddl_auto), |a, v| { a.ddl = v > 0; a.ddl_auto = v == 2; }))
                        .child(div().pt(px(2.)).text_size(px(12.)).text_color(t.fa).child(if matches!(env, Env::Staging | Env::Prod) || commit == Some(false) { "Ask: Claude Code asks you each time. Auto: no question. Here Claude's changes still wait for your Commit." } else { "Ask: Claude Code asks you each time. Auto: no question, the change is saved at once." })) })
                .child(div().mt(px(8.)).flex().flex_wrap().gap(px(16.)).py(px(4.))
                    .child(div().flex().items_center().gap(px(8.)).child(sw("dbglobal", global).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { d.global = !d.global; } w.redraw(OVER, cx); }))).child(div().text_size(px(13.)).child("Show in every project")))
                    ))
            .child(div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd)
                .child(div().relative().child(probe("dbdlg-test-result")).flex_1().min_w(px(160.)).text_size(px(12.5)).text_color(match &test { Some(Ok(_)) => t.green, Some(Err(_)) => t.red, None => t.fa }).child(if testing { self.db.setup.get("test").cloned().unwrap_or_else(|| "Testing…".to_string()) } else { match &test { Some(Ok(s)) => s.clone(), Some(Err(e)) => e.clone(), None => String::new() } }))
                .children(match &test { Some(Err(e)) if !testing => { let root = if self.db.dlg.as_ref().is_some_and(|d| d.from_here) { String::new() } else { self.db_root() }; self.inst_button(t, "dbdlg-install", e, &root, cx, |w, _, cx| if w.db.dlg.is_some() { w.db_dlg_test(cx) }) } _ => None })
                .when(editing, |d| d.child(div().id("dbdlg-delete").relative().child(probe("dbdlg-delete")).child(ghost(t).text_color(t.red).child("Remove")).on_click(cx.listener(|w, _, _, cx| w.db_dlg_delete(cx)))))
                // (0.11.1) a connection kept on another machine: a copy kept on this device (its password is typed again here)
                .when(editing && remote_project && !(global && from_here), |d| d.child(div().id("dbdlg-copy").relative().child(probe("dbdlg-copy")).child(ghost(t).child("Copy to this device")).on_click(cx.listener(|w, _, _, cx| w.db_dlg_copy_here(cx)))))
                .child(div().id("dbdlg-test").relative().child(probe("dbdlg-test")).child(ghost(t).child("Test")).on_click(cx.listener(|w, _, _, cx| w.db_dlg_test(cx))))
                .child(div().id("dbdlg-save").relative().child(probe("dbdlg-save")).child(primary(t).child("Save")).on_click(cx.listener(|w, _, _, cx| w.db_dlg_save(cx)))))
            .into_any_element()
    }
}

/// (0.14.0) A table's name as shown (Redis' "*" is all keys).
pub fn table_label(name: &str) -> String { if name == "*" { "All keys".into() } else { name.to_string() } }
/// (0.14.0) What a table's filter box takes, in its database's words.
pub fn filter_hint(e: Engine) -> &'static str {
    match e {
        Engine::Redis | Engine::Valkey => "Keys: a pattern, e.g. user:* (or a part of the name)",
        Engine::Mongodb => "Filter, e.g. {status: 'paid', total: {$gt: 10}}",
        Engine::Influxdb => "Condition, e.g. host = 'a' (the time range is above)",
        Engine::Qdrant => "Filter (Qdrant JSON), e.g. {\"must\": [{\"key\": \"city\", \"match\": {\"value\": \"Paris\"}}]}",
        Engine::Chroma => "Where (JSON), e.g. {\"city\": \"Paris\"}",
        Engine::Weaviate => "Where (JSON), e.g. {\"path\": [\"city\"], \"operator\": \"Equal\", \"valueText\": \"Paris\"}",
        Engine::Milvus => "Filter expression, e.g. city == \"Paris\" and year > 2020",
        Engine::Pinecone => "Metadata filter (JSON), e.g. {\"city\": {\"$eq\": \"Paris\"}}",
        _ => "Filter: a WHERE condition, e.g. status = 'paid'",
    }
}
/// (0.14.0) The picker's id of an engine itself (a connection saved before 0.14.0 has no flavor).
pub fn flavor_of(e: Engine) -> &'static str { crate::core::db::config::FLAVORS.iter().find(|f| f.engine == e && (f.label == e.label() || f.id == "mssql")).map(|f| f.id).unwrap_or("postgres") }
/// (0.14.0) A type's mark in the picker and the list: its initials on its own colour (no vendor artwork in the app).
pub fn brand(id: &str) -> (&'static str, gpui_kit::Hsla) {
    let c = |h: f32, s: f32, l: f32| gpui_kit::hsla(h / 360., s, l, 1.);
    match id {
        "postgres" => ("Pg", c(210., 0.55, 0.42)), "mysql" => ("My", c(28., 0.85, 0.48)), "mariadb" => ("Ma", c(25., 0.45, 0.35)), "oracle" => ("Or", c(2., 0.75, 0.48)),
        "mssql" => ("SQ", c(355., 0.7, 0.45)), "sqlite" => ("SL", c(205., 0.6, 0.48)), "duckdb" => ("Du", c(48., 0.9, 0.45)), "redis" => ("Re", c(4., 0.75, 0.5)),
        "valkey" => ("Va", c(222., 0.55, 0.5)), "mongodb" => ("Mo", c(130., 0.5, 0.38)), "influxdb" => ("In", c(265., 0.55, 0.5)), "qdrant" => ("Qd", c(340., 0.7, 0.5)),
        "chroma" => ("Ch", c(35., 0.85, 0.5)), "weaviate" => ("We", c(150., 0.55, 0.4)), "milvus" => ("Mi", c(195., 0.7, 0.42)), "pinecone" => ("Pi", c(160., 0.35, 0.3)),
        "supabase" => ("Su", c(153., 0.6, 0.38)), "neon" => ("Ne", c(160., 0.75, 0.38)), "cockroachdb" => ("Co", c(250., 0.55, 0.5)), "yugabytedb" => ("Yb", c(18., 0.8, 0.5)),
        "tidb" => ("Ti", c(0., 0.7, 0.45)), "planetscale" => ("PS", c(0., 0., 0.25)), "turso" => ("Tu", c(170., 0.6, 0.4)), "timescaledb" => ("Ts", c(45., 0.8, 0.45)),
        "questdb" => ("Qu", c(330., 0.6, 0.45)), "pgvector" => ("pv", c(210., 0.45, 0.45)), _ => ("DB", c(0., 0., 0.45)),
    }
}

fn short_n(n: u64) -> String { if n >= 1_000_000 { format!("{:.1}M", n as f64 / 1e6) } else if n >= 10_000 { format!("{}k", n / 1000) } else { n.to_string() } }

pub use crate::core::db::plan::plan_summary;

/// A readable type for what the server reports (MariaDB/MySQL wire types).
pub fn type_name(t: &str) -> String {
    match t { "longlong" => "bigint", "long" => "int", "short" => "smallint", "tiny" => "tinyint", "int24" => "mediumint", "newdecimal" | "decimal" => "decimal", "var_string" | "varchar" => "varchar",
        "string" => "char", "blob" | "long_blob" | "medium_blob" | "tiny_blob" => "text", "newdate" => "date", x => x }.to_string()
}
