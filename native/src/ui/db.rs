//! The Database view: connections (left: connection → databases → tables and views), tabs of table views and SQL
//! consoles (right), the results grid, Commit / Roll back for manual commit, and the questions asked before a risky
//! statement runs (no WHERE, a prod database, a schema change that commits at once). Every action is a request that runs
//! on this Mac or, for a remote project's connection, on the other Mac (core::db::ops).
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
    pub tabs: Vec<DbTab>,
    pub active: Option<String>,
    /// manual commit: (a transaction is open, changes waiting)
    pub tx: HashMap<String, (bool, u32)>,
    pub dlg: Option<ConnDlg>,
    pub search: Option<Entity<InputState>>,
    pub confirm: Option<Confirm>,
    /// statements you ran: (connection, sql, ok, ms)
    pub history: Vec<(String, String, bool, u64)>,
    /// quitting with changes not committed was answered
    pub quit_ok: bool,
    /// a console's Save: its name box
    pub saving: Option<(String, Entity<InputState>)>,
    /// a console shows the history instead of its result
    pub show_history: HashSet<String>,
}

pub enum TabKind { Table { db: String, table: String }, Console { db: String } }

pub struct DbTab {
    pub id: String,
    pub conn: String,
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
}

#[derive(Clone, PartialEq, Default, Debug)]
pub enum Act { #[default] Run, Quit, Disconnect(String) }
pub struct Confirm { pub title: String, pub body: String, pub tab: String, pub sql: String, pub danger: bool, pub act: Act }

/// The Add / Edit connection popup.
pub struct ConnDlg {
    pub editing: Option<String>,
    pub name: Entity<InputState>, pub host: Entity<InputState>, pub port: Entity<InputState>, pub user: Entity<InputState>,
    pub pass: Entity<InputState>, pub database: Entity<InputState>,
    pub ssh_host: Entity<InputState>, pub ssh_user: Entity<InputState>, pub ssh_port: Entity<InputState>, pub ssh_key: Entity<InputState>,
    pub engine: Engine, pub env: Env, pub commit: Option<bool>, pub ssh: bool, pub allow: crate::core::db::config::Allow, pub global: bool, pub from_here: bool,
    pub test: Option<Result<String, String>>, pub testing: bool,
}

fn key(conn: &str, db: &str) -> String { format!("{conn}\u{1}{db}") }
fn env_color(t: &Theme, e: Env) -> gpui_kit::Hsla { match e { Env::Prod => t.red, Env::Staging => t.amber, Env::Dev => t.blue, Env::Local => t.green } }

impl Workspace {
    /// The connections of the active project, then the ones shown in every project.
    pub fn db_conns(&self) -> Vec<DbConn> {
        let mut v: Vec<DbConn> = self.project().map(|p| p.dbs.clone()).unwrap_or_default();
        for g in &self.saved.settings.dbs_global { if !v.iter().any(|c| c.id == g.id) { v.push(g.clone()); } }
        v
    }
    pub fn db_conn(&self, id: &str) -> Option<DbConn> { self.db_conns().into_iter().find(|c| c.id == id) }
    fn db_req(&mut self, tag: String, conn: &str, op: DbOp) {
        let Some(cfg) = self.db_conn(conn) else { return };
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        crate::core::db::ops::request(tag, root, cfg, op);
    }
    pub fn open_db(&mut self, cx: &mut Context<Self>) { self.center = crate::ui::shell::Center::Database; cx.notify(); }

    pub fn db_toggle_conn_pub(&mut self, id: &str, cx: &mut Context<Self>) { self.db_toggle_conn(id, cx) }
    fn db_toggle_conn(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.db.expanded.remove(id) { cx.notify(); return }
        self.db.expanded.insert(id.to_string());
        if !matches!(self.db.databases.get(id), Some(Ok(_))) { self.db.busy.insert(id.to_string()); self.db_req(format!("dbs\u{1}{id}"), id, DbOp::Connect); }
        cx.notify();
    }
    fn db_toggle_db(&mut self, conn: &str, db: &str, cx: &mut Context<Self>) {
        let k = key(conn, db);
        if self.db.expanded.remove(&k) { cx.notify(); return }
        self.db.expanded.insert(k.clone());
        if !self.db.tables.contains_key(&k) { self.db_req(format!("tables\u{1}{conn}\u{1}{db}"), conn, DbOp::Tables { db: db.into() }); }
        cx.notify();
    }
    fn db_new_tab(&mut self, conn: &str, title: String, kind: TabKind, window: &mut Window, cx: &mut Context<Self>) -> String {
        let id = format!("dbt{}", crate::core::store::uid());
        let (filter, editor) = match &kind {
            TabKind::Table { .. } => (Some(cx.new(|cx| InputState::new(window, cx).placeholder("Filter: a WHERE condition, e.g. status = 'paid'"))), None),
            TabKind::Console { .. } => (None, Some(cx.new(|cx| EditorState::new(window, cx).language("sql").default_value("")))),
        };
        self.db.tabs.push(DbTab { id: id.clone(), conn: conn.into(), title, kind, rows: None, loading: false, total: None, offset: 0, order: None, filter, editor, edits: BTreeMap::new(), sel: None, editing: None, describe: None, view: "data", msg: None });
        self.db.active = Some(id.clone());
        self.center = crate::ui::shell::Center::Database;
        id
    }
    /// Open a table (or view): its first page and its row count.
    pub fn db_open_table(&mut self, conn: &str, db: &str, table: &str, filter: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.db_new_tab(conn, table.to_string(), TabKind::Table { db: db.into(), table: table.into() }, window, cx);
        if let (Some(f), Some(tab)) = (filter, self.db.tabs.iter().find(|t| t.id == id)) { if let Some(inp) = tab.filter.clone() { inp.update(cx, |s, cx| s.set_value(f, window, cx)); } }
        self.db_reload(&id, cx);
    }
    pub fn db_open_console(&mut self, conn: &str, db: &str, sql: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> String {
        let n = self.db.tabs.iter().filter(|t| matches!(t.kind, TabKind::Console { .. })).count() + 1;
        let id = self.db_new_tab(conn, format!("Console {n}"), TabKind::Console { db: db.into() }, window, cx);
        if let Some(sql) = sql { if let Some(ed) = self.db.tabs.iter().find(|t| t.id == id).and_then(|t| t.editor.clone()) { ed.update(cx, |s, cx| s.set_value(sql, window, cx)); } }
        cx.notify();
        id
    }
    fn db_reload(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) else { return };
        let TabKind::Table { db, table } = &t.kind else { return };
        let filter = t.filter.as_ref().map(|f| f.read(cx).value().to_string()).unwrap_or_default();
        let (db, table, order, offset, conn) = (db.clone(), table.clone(), t.order.clone(), t.offset, t.conn.clone());
        t.loading = true; t.edits.clear(); t.editing = None; t.msg = None;
        self.db_req(format!("page\u{1}{tab}"), &conn, DbOp::Page { db: db.clone(), table: table.clone(), filter: filter.clone(), order, offset, limit: PAGE });
        self.db_req(format!("count\u{1}{tab}"), &conn, DbOp::Count { db, table, filter });
        cx.notify();
    }

    /// Run what is under the cursor (or the selection) in a console; risky statements are asked about first.
    pub fn db_run(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(t) = self.db.tabs.iter().find(|t| t.id == tab) else { return };
        let Some(ed) = t.editor.clone() else { return };
        let (text, sel) = { let s = ed.read(cx); (s.value().to_string(), s.selected_range()) };
        let sql = if sel.end > sel.start && sel.end <= text.len() { text[sel.start..sel.end].trim().to_string() } else { safety::statement_at(&text, ed.read(cx).cursor()) };
        if sql.is_empty() { return }
        let conn = t.conn.clone();
        self.db_ask_then_run(tab, &conn, sql, cx);
    }
    fn db_ask_then_run(&mut self, tab: &str, conn: &str, sql: String, cx: &mut Context<Self>) {
        let Some(cfg) = self.db_conn(conn) else { return };
        let st = safety::classify(&sql);
        let pending = self.db.tx.get(conn).map(|x| x.1).unwrap_or(0);
        let manual = !cfg.auto_commit();
        let q = if st.no_where {
            // how many rows: counted first, then asked (DbUi "touched")
            self.db_req(format!("touched\u{1}{tab}\u{1}{}", sql.len()), conn, DbOp::RowsTouched { sql: sql.clone() });
            Some(Confirm { title: format!("{} without WHERE", st.verb), body: "This changes every row of the table. Counting the rows…".into(), tab: tab.into(), sql: sql.clone(), danger: true, act: Act::Run })
        } else if st.kind == Kind::Schema && matches!(cfg.engine, Engine::Mariadb | Engine::Mysql) && (manual || cfg.env == Env::Prod) {
            Some(Confirm { title: format!("{} is saved at once", st.verb), body: format!("MariaDB and MySQL save schema changes immediately: they can't be rolled back{}.", if pending > 0 { format!(", and it also commits your {pending} waiting change{}", if pending == 1 { "" } else { "s" }) } else { String::new() }), tab: tab.into(), sql: sql.clone(), danger: true, act: Act::Run })
        } else if cfg.env == Env::Prod && matches!(st.kind, Kind::Write | Kind::Schema) {
            Some(Confirm { title: "A production database".into(), body: format!("This {} changes data on {} (prod).{}", st.verb, cfg.name, if manual { " It waits in a transaction until you Commit." } else { "" }), tab: tab.into(), sql: sql.clone(), danger: true, act: Act::Run })
        } else { None };
        match q { Some(c) => { self.db.confirm = Some(c); cx.notify(); } None => self.db_exec(tab, conn, sql, cx) }
    }
    fn db_exec(&mut self, tab: &str, conn: &str, sql: String, cx: &mut Context<Self>) {
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) { t.loading = true; t.msg = None; }
        self.db.show_history.remove(tab);
        self.db.history.insert(0, (conn.to_string(), sql.clone(), true, 0)); self.db.history.truncate(200);
        self.db_req(format!("run\u{1}{tab}"), conn, DbOp::Run { sql, limit: PAGE });
        cx.notify();
    }
    /// Changes waiting for Commit, on every connection.
    pub fn db_pending(&self) -> u32 { self.db.tx.values().map(|x| x.1).sum() }
    /// ⌘Q: with changes not committed, asked first (they are rolled back).
    pub fn quit_or_ask(&mut self, cx: &mut Context<Self>) {
        let n = self.db_pending();
        if n == 0 || self.db.quit_ok { cx.quit(); return }
        self.center = crate::ui::shell::Center::Database;
        self.db.confirm = Some(Confirm { title: format!("{n} change{} not committed", if n == 1 { "" } else { "s" }), body: "Quitting rolls them back. Commit them first to keep them.".into(), tab: String::new(), sql: String::new(), danger: true, act: Act::Quit });
        cx.notify();
    }
    fn db_ask_disconnect(&mut self, conn: &str, cx: &mut Context<Self>) {
        let n = self.db.tx.get(conn).map(|x| x.1).unwrap_or(0);
        if n == 0 { self.db_disconnect(conn, cx); return }
        self.db.confirm = Some(Confirm { title: format!("{n} change{} not committed", if n == 1 { "" } else { "s" }), body: "Disconnecting rolls them back. Commit them first to keep them.".into(), tab: String::new(), sql: String::new(), danger: true, act: Act::Disconnect(conn.into()) });
        cx.notify();
    }
    pub fn db_disconnect(&mut self, conn: &str, cx: &mut Context<Self>) {
        self.db_req(format!("disc\u{1}{conn}"), conn, DbOp::Disconnect);
        self.db.tx.remove(conn); self.db.databases.remove(conn); self.db.expanded.remove(conn);
        self.db.expanded.retain(|k| !k.starts_with(&format!("{conn}\u{1}"))); self.db.tables.retain(|k, _| !k.starts_with(&format!("{conn}\u{1}")));
        self.flash("Disconnected", cx); cx.notify();
    }
    /// Saved queries: `.tern/queries/*.sql` in the project (kept with it, in git if you like).
    pub fn db_saved_queries(&self) -> Vec<(String, String)> {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return vec![] };
        if crate::core::remote::is_remote(&root) { return vec![] }
        let mut v: Vec<(String, String)> = std::fs::read_dir(std::path::Path::new(&root).join(".tern/queries")).into_iter().flatten().flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "sql")).map(|e| (e.path().file_stem().unwrap_or_default().to_string_lossy().to_string(), e.path().to_string_lossy().to_string())).collect();
        v.sort(); v
    }
    fn db_save_query(&mut self, tab: &str, name: &str, cx: &mut Context<Self>) {
        let Some(root) = self.project().map(|p| p.root.clone()) else { return };
        let Some(ed) = self.db.tabs.iter().find(|t| t.id == tab).and_then(|t| t.editor.clone()) else { return };
        let slug: String = name.trim().chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '-' }).collect::<String>().trim_matches('-').to_string();
        if slug.is_empty() { return }
        let path = format!("{root}/.tern/queries/{slug}.sql");
        match crate::core::fsx::write_file(&path, &ed.read(cx).value()) { Ok(()) => { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) { t.title = slug.clone(); } self.flash(&format!("Saved as .tern/queries/{slug}.sql"), cx) } Err(e) => self.flash(&e, cx) }
        self.db.saving = None; cx.notify();
    }
    fn db_open_saved(&mut self, name: &str, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        let sql = std::fs::read_to_string(path).unwrap_or_default();
        // the connection of the tab you are in, else the first
        let conn = self.db.active.as_ref().and_then(|a| self.db.tabs.iter().find(|t| &t.id == a)).map(|t| t.conn.clone()).or_else(|| self.db_conns().first().map(|c| c.id.clone()));
        let Some(conn) = conn else { self.flash("Add a connection first", cx); return };
        let db = self.db_conn(&conn).map(|c| c.database).unwrap_or_default();
        let id = self.db_open_console(&conn, &db, Some(sql), window, cx);
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == id) { t.title = name.to_string(); }
    }
    fn db_commit(&mut self, conn: &str, keep: bool, cx: &mut Context<Self>) { self.db_req(format!("commit\u{1}{conn}"), conn, DbOp::Commit { keep }); cx.notify(); }
    fn db_cancel(&mut self, conn: &str, cx: &mut Context<Self>) { self.db_req(format!("cancel\u{1}{conn}"), conn, DbOp::Cancel); self.flash("Stopping…", cx); }

    /// Submit the cell edits of a table tab: one UPDATE per row, by its primary key.
    fn db_submit_edits(&mut self, tab: &str, cx: &mut Context<Self>) {
        let Some(t) = self.db.tabs.iter().find(|t| t.id == tab) else { return };
        let TabKind::Table { db, table } = &t.kind else { return };
        let Some(Ok(rows)) = &t.rows else { return };
        let pk: Vec<String> = t.describe.as_ref().map(|d| d.columns.iter().filter(|c| c.key == "PRI").map(|c| c.name.clone()).collect()).unwrap_or_default();
        if pk.is_empty() { self.flash("This table has no primary key: edit it with an UPDATE in a console", cx); return }
        let q = crate::core::db::driver::q;
        let lit = |v: &Option<String>| match v { None => "NULL".to_string(), Some(s) => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''")) };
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
        match parts.as_slice() {
            ["dbs", conn] => { self.db.busy.remove(*conn); self.db.databases.insert(conn.to_string(), r.map(|v| v["databases"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default()));
                // one database set on the connection: open it
                if let (Some(c), Some(Ok(list))) = (self.db_conn(conn), self.db.databases.get(*conn).cloned()) { let only = if !c.database.is_empty() { Some(c.database.clone()) } else if list.len() == 1 { Some(list[0].clone()) } else { None }; if let Some(d) = only { if !self.db.expanded.contains(&key(conn, &d)) { self.db_toggle_db(conn, &d, cx); } } } }
            ["tables", conn, db] => { if let Ok(v) = r { if let Ok(t) = serde_json::from_value::<Vec<TableInfo>>(v) { self.db.tables.insert(key(conn, db), t); } } else if let Err(e) = r { self.flash(&e, cx); } }
            ["page", tab] => { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) { t.loading = false; t.rows = Some(r.and_then(|v| serde_json::from_value::<Rows>(v).map_err(|e| e.to_string())));
                if t.describe.is_none() { if let TabKind::Table { db, table } = &t.kind { let (c, d, tb) = (t.conn.clone(), db.clone(), table.clone()); self.db_req(format!("desc\u{1}{tab}"), &c, DbOp::Describe { db: d, table: tb }); } } } }
            ["count", tab] => { if let (Some(t), Ok(v)) = (self.db.tabs.iter_mut().find(|t| t.id == *tab), r) { t.total = v.as_u64(); } }
            ["desc", tab] => { if let (Some(t), Ok(v)) = (self.db.tabs.iter_mut().find(|t| t.id == *tab), r) { t.describe = serde_json::from_value(v).ok(); } }
            ["run", tab] => {
                let mut conn = None;
                if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) {
                    t.loading = false; conn = Some(t.conn.clone());
                    match r {
                        Ok(v) => { let rows: Option<Rows> = serde_json::from_value(v["rows"].clone()).ok();
                            if let Some(rw) = &rows { t.msg = Some((if rw.cols.is_empty() { format!("{} row{} changed · {} ms", rw.affected, if rw.affected == 1 { "" } else { "s" }, rw.ms) } else { format!("{}{} row{} · {} ms", rw.rows.len(), if rw.more { "+" } else { "" }, if rw.rows.len() == 1 { "" } else { "s" }, rw.ms) }, false)); }
                            if rows.as_ref().is_some_and(|x| !x.cols.is_empty()) { t.rows = rows.map(Ok); }
                            if let (Some(o), Some(p)) = (v["tx"]["open"].as_bool(), v["tx"]["pending"].as_u64()) { self.db.tx.insert(t.conn.clone(), (o, p as u32)); } }
                        Err(e) => { t.msg = Some((e, true)); if let Some(h) = self.db.history.first_mut() { h.2 = false; } }
                    }
                }
                let _ = conn;
            }
            ["edit", tab, last] => {
                match r { Err(e) => { self.flash(&format!("Not saved: {e}"), cx); }
                    Ok(v) => if let (Some(o), Some(p)) = (v["tx"]["open"].as_bool(), v["tx"]["pending"].as_u64()) { if let Some(c) = self.db.tabs.iter().find(|t| t.id == *tab).map(|t| t.conn.clone()) { self.db.tx.insert(c, (o, p as u32)); } } }
                if *last == "last" { self.db_reload(tab, cx); self.flash("Changes submitted", cx); }
            }
            ["commit", conn] => { match r { Ok(v) => { let o = v["tx"]["open"].as_bool().unwrap_or(false); self.db.tx.insert(conn.to_string(), (o, 0)); self.flash("Done", cx); } Err(e) => self.flash(&e, cx) }
                let tabs: Vec<String> = self.db.tabs.iter().filter(|t| t.conn == *conn && matches!(t.kind, TabKind::Table { .. })).map(|t| t.id.clone()).collect(); for t in tabs { self.db_reload(&t, cx); } }
            ["touched", tab, _] => { if let Some(c) = self.db.confirm.as_mut().filter(|c| c.tab == *tab) { c.body = match r.ok().and_then(|v| v.as_u64()) { Some(n) => format!("This changes every row of the table: {n} row{}.", if n == 1 { "" } else { "s" }), None => "This changes every row of the table.".into() }; } }
            ["test"] => { if let Some(d) = self.db.dlg.as_mut() { d.testing = false; d.test = Some(r.map(|v| { let n = v["databases"].as_array().map(|a| a.len()).unwrap_or(0); format!("Connected · {n} database{}", if n == 1 { "" } else { "s" }) })); } }
            ["explain", tab] => { if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == *tab) { t.msg = Some(match r { Ok(v) => (plan_summary(v.as_str().unwrap_or("")), false), Err(e) => (e, true) }); } }
            ["txs", conn] => { if let Ok(v) = r { if let (Some(o), Some(p)) = (v["tx"]["open"].as_bool(), v["tx"]["pending"].as_u64()) { self.db.tx.insert(conn.to_string(), (o, p as u32)); if p > 0 { self.flash(&format!("Claude changed data: {p} change{} wait for your Commit in Databases", if p == 1 { "" } else { "s" }), cx); } } } }
            ["cancel", _] => {}
            _ => {}
        }
        let _ = window;
        cx.notify();
    }

    /// After Claude's database tools: db_show opens the table or query in the Database view; after db_execute, what waits for
    /// Commit on that connection is asked (the Commit / Roll back bar shows).
    pub fn db_after_claude(&mut self, name: &str, input: &Value, window: &mut Window, cx: &mut Context<Self>) {
        let key = input["connection"].as_str().unwrap_or("");
        let conns = self.db_conns();
        let Some(c) = conns.iter().find(|c| c.id == key).or_else(|| conns.iter().find(|c| c.name.eq_ignore_ascii_case(key))).or_else(|| (conns.len() == 1).then(|| &conns[0])).cloned() else { return };
        if name.ends_with("db_execute") { self.db_req(format!("txs\u{1}{}", c.id), &c.id, DbOp::TxState); return }
        let db = input["database"].as_str().map(str::to_string).filter(|s| !s.is_empty()).unwrap_or(c.database.clone());
        if let Some(sql) = input["sql"].as_str().filter(|s| !s.trim().is_empty()) {
            let tab = self.db_open_console(&c.id, &db, Some(sql.to_string()), window, cx);
            if let (Some(t), Some(title)) = (self.db.tabs.iter_mut().find(|t| t.id == tab), input["title"].as_str()) { t.title = title.chars().take(40).collect(); }
            self.db_exec(&tab, &c.id, sql.to_string(), cx);
        } else if let Some(table) = input["table"].as_str() {
            self.db_open_table(&c.id, &db, table, input["filter"].as_str().map(str::to_string).filter(|f| !f.is_empty()), window, cx);
        }
        self.flash("Claude showed this in Databases", cx);
    }
    /// The whole Database view.
    pub fn db_view(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.db.search.is_none() { self.db.search = Some(cx.new(|cx| InputState::new(window, cx).placeholder("Search tables"))); }
        div().flex_1().min_w_0().min_h_0().flex().gap(px(8.))
            .child(self.db_panel(t, cx))
            .child(div().flex_1().min_w_0().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden()
                .child(self.db_tabs_bar(t, cx))
                .child(self.db_tab_body(t, window, cx)))
            .children(self.db_confirm_card(t, cx))
            .into_any_element()
    }

    fn db_panel(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let conns = self.db_conns();
        let q = self.db.search.as_ref().map(|s| s.read(cx).value().to_lowercase()).unwrap_or_default();
        let row = |id: String| div().id(SharedString::from(id.clone())).relative().child(probe(id)).cursor_pointer().min_h(px(28.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover));
        let mut list = div().flex().flex_col().gap(px(1.));
        if conns.is_empty() {
            list = list.child(div().p(px(10.)).text_size(px(13.)).text_color(t.mu).child("No databases yet. Add a connection: MariaDB or MySQL, directly or through SSH. Passwords are kept in your Mac's Keychain."));
        }
        for (ci, c) in conns.iter().enumerate() {
            let open = self.db.expanded.contains(&c.id);
            let (id1, id2) = (c.id.clone(), c.id.clone());
            let busy = self.db.busy.contains(&c.id);
            let tx = self.db.tx.get(&c.id).copied().unwrap_or_default();
            list = list.child(row(format!("dbc-{ci}")).child(icon(if open { "chevd" } else { "chev" }, 12., t.fa)).child(div().size(px(8.)).flex_none().rounded(px(4.)).bg(env_color(t, c.env)))
                .child(div().flex_1().min_w_0().flex().flex_col().child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().font_weight(FontWeight::MEDIUM).child(c.name.clone())).child(div().overflow_hidden().whitespace_nowrap().text_ellipsis().text_size(px(11.5)).text_color(t.fa).child(c.subtitle())))
                .when(busy, |d| d.child(spin(12., t.mu))).when(tx.1 > 0, |d| d.child(div().px(px(5.)).rounded(px(5.)).bg(t.amber.opacity(0.2)).text_color(t.amber).text_size(px(11.)).child(tx.1.to_string())))
                .when(matches!(self.db.databases.get(&c.id), Some(Ok(_))), |d| { let id3 = c.id.clone(); d.child(div().id(SharedString::from(format!("dbc-disc-{ci}"))).relative().child(probe(format!("dbc-disc-{ci}"))).cursor_pointer().px(px(3.)).text_size(px(12.)).text_color(t.fa).hover(|s| s.text_color(t.red)).tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("Disconnect").build(window, cx)).child("⏏").on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.db_ask_disconnect(&id3, cx); }))) })
                .child(div().id(SharedString::from(format!("dbc-edit-{ci}"))).relative().child(probe(format!("dbc-edit-{ci}"))).cursor_pointer().px(px(4.)).text_color(t.fa).hover(|s| s.text_color(t.tx)).child("⋯").on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.db_open_dialog(Some(id2.clone()), window, cx); })))
                .on_click(cx.listener(move |w, _, _, cx| w.db_toggle_conn(&id1, cx))));
            if !open { continue }
            match self.db.databases.get(&c.id) {
                None => {}
                Some(Err(e)) => { list = list.child(div().pl(px(26.)).pr(px(8.)).py(px(4.)).text_size(px(12.)).text_color(t.red).child(e.clone())); }
                Some(Ok(dbs)) => for (di, d) in dbs.iter().enumerate() {
                    let k = key(&c.id, d); let dopen = self.db.expanded.contains(&k);
                    let (c1, d1, c2, d2) = (c.id.clone(), d.clone(), c.id.clone(), d.clone());
                    list = list.child(row(format!("dbd-{ci}-{di}")).pl(px(22.)).child(icon(if dopen { "chevd" } else { "chev" }, 11., t.fa)).child(icon("database", 13., t.blue)).child(div().flex_1().child(d.clone()))
                        .child(div().id(SharedString::from(format!("dbq-{ci}-{di}"))).relative().child(probe(format!("dbq-{ci}-{di}"))).cursor_pointer().px(px(6.)).h(px(20.)).flex().items_center().rounded(px(5.)).bg(t.chip).text_size(px(11.)).text_color(t.mu).hover(|s| s.text_color(t.tx)).child("SQL")
                            .on_click(cx.listener(move |w, _, window, cx| { cx.stop_propagation(); w.db_open_console(&c2, &d2, None, window, cx); })))
                        .on_click(cx.listener(move |w, _, _, cx| w.db_toggle_db(&c1, &d1, cx))));
                    if !dopen { continue }
                    for (ti, tb) in self.db.tables.get(&k).cloned().unwrap_or_default().iter().enumerate().filter(|(_, x)| q.is_empty() || x.name.to_lowercase().contains(&q)) {
                        let (c3, d3, n3) = (c.id.clone(), d.clone(), tb.name.clone());
                        list = list.child(row(format!("dbt-{ci}-{di}-{ti}")).pl(px(44.)).child(icon("table", 12., if tb.kind == "view" { t.clay } else { t.mu })).child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(tb.name.clone()))
                            .when_some(tb.rows, |d, n| d.child(div().text_size(px(11.)).text_color(t.fa).child(short_n(n))))
                            .on_click(cx.listener(move |w, _, window, cx| w.db_open_table(&c3, &d3, &n3, None, window, cx))));
                    }
                },
            }
        }
        div().w(px(280.)).flex_none().min_h_0().flex().flex_col().rounded(px(14.)).bg(t.island).border_1().border_color(t.bd).overflow_hidden()
            .child(div().h(px(44.)).flex_none().flex().items_center().gap(px(8.)).px(px(12.)).border_b_1().border_color(t.bd).child(icon("database", 15., t.blue)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child("Databases"))
                .child(div().id("db-add").relative().child(probe("db-add")).cursor_pointer().h(px(26.)).px(px(9.)).flex().items_center().gap(px(4.)).rounded(px(7.)).bg(t.chip).text_size(px(12.5)).hover(|s| s.bg(t.hover)).child(icon("plus", 12., t.mu)).child("Add")
                    .on_click(cx.listener(|w, _, window, cx| w.db_open_dialog(None, window, cx)))))
            .when_some(self.db.search.clone(), |d, s| d.child(div().px(px(10.)).py(px(8.)).border_b_1().border_color(t.bd).child(Input::new(&s).small())))
            .child(div().id("db-list").flex_1().min_h_0().overflow_y_scroll().p(px(6.)).child(list))
            .children({ let saved = self.db_saved_queries(); (!saved.is_empty()).then(|| div().flex_none().max_h(px(220.)).flex().flex_col().border_t_1().border_color(t.bd)
                .child(div().px(px(12.)).pt(px(8.)).pb(px(4.)).text_size(px(11.5)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("SAVED QUERIES"))
                .child(div().id("db-saved").flex_1().min_h_0().overflow_y_scroll().px(px(6.)).pb(px(6.)).children(saved.into_iter().enumerate().map(|(i, (name, path))| { let n2 = name.clone();
                    div().id(SharedString::from(format!("dbsq-{i}"))).relative().child(probe(format!("dbsq-{i}"))).cursor_pointer().h(px(26.)).px(px(8.)).flex().items_center().gap(px(6.)).rounded(px(7.)).text_size(px(13.)).hover(|s| s.bg(t.hover))
                        .child(icon("file", 12., t.mu)).child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(name))
                        .on_click(cx.listener(move |w, _, window, cx| w.db_open_saved(&n2, &path, window, cx))) })))) })
            .into_any_element()
    }

    fn db_tabs_bar(&self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let active = self.db.active.clone();
        let conns = self.db_conns();
        div().h(px(42.)).flex_none().flex().items_center().gap(px(4.)).px(px(8.)).border_b_1().border_color(t.bd).overflow_x_hidden()
            .children(self.db.tabs.iter().map(|x| { let on = active.as_deref() == Some(&x.id); let (id1, id2) = (x.id.clone(), x.id.clone());
                let env = conns.iter().find(|c| c.id == x.conn).map(|c| c.env).unwrap_or_default();
                div().id(SharedString::from(format!("dbtab-{}", x.id))).relative().child(probe(format!("dbtab-{}", x.id))).cursor_pointer().h(px(30.)).max_w(px(220.)).px(px(10.)).flex().items_center().gap(px(6.)).rounded(px(8.)).text_size(px(13.))
                    .when(on, |d| d.bg(t.island2).text_color(t.tx)).when(!on, |d| d.text_color(t.mu).hover(|s| s.bg(t.hover)))
                    .child(div().size(px(6.)).rounded(px(3.)).bg(env_color(t, env))).child(icon(if matches!(x.kind, TabKind::Console { .. }) { "term" } else { "table" }, 12., t.mu))
                    .child(div().min_w_0().overflow_hidden().whitespace_nowrap().text_ellipsis().child(x.title.clone()))
                    .child(div().id(SharedString::from(format!("dbtabx-{}", x.id))).rounded(px(4.)).hover(|s| s.bg(t.bd2)).child(icon("x", 11., t.fa)).on_click(cx.listener(move |w, _, _, cx| { cx.stop_propagation(); w.db.tabs.retain(|t| t.id != id2); if w.db.active.as_deref() == Some(id2.as_str()) { w.db.active = w.db.tabs.last().map(|t| t.id.clone()); } cx.notify(); })))
                    .on_click(cx.listener(move |w, _, _, cx| { w.db.active = Some(id1.clone()); cx.notify(); })) }))
            .into_any_element()
    }

    fn db_tab_body(&mut self, t: &Theme, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(id) = self.db.active.clone() else {
            return div().flex_1().flex().items_center().justify_center().text_color(t.mu).text_size(px(13.5)).child("Open a table on the left, or a SQL console with its SQL button. Or ask Claude: it can read your data, write queries and show results here.").into_any_element()
        };
        let Some(tab) = self.db.tabs.iter().find(|x| x.id == id) else { return div().into_any_element() };
        let conn = tab.conn.clone();
        let cfg = self.db_conn(&conn);
        let tx = self.db.tx.get(&conn).copied().unwrap_or_default();
        let b = |idn: String, label: &str| div().id(SharedString::from(idn.clone())).relative().child(probe(idn)).cursor_pointer().h(px(26.)).px(px(10.)).flex().items_center().rounded(px(7.)).bg(t.chip).text_size(px(12.5)).text_color(t.tx).hover(|s| s.bg(t.hover)).child(label.to_string());
        // manual commit: what waits, and Commit / Roll back
        let txbar = (tx.1 > 0).then(|| { let (c1, c2) = (conn.clone(), conn.clone());
            div().flex_none().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.)).bg(t.amber.opacity(0.12)).border_b_1().border_color(t.amber.opacity(0.4)).text_size(px(13.))
                .child(div().flex_1().child(format!("{} change{} not committed{}", tx.1, if tx.1 == 1 { "" } else { "s" }, cfg.as_ref().map(|c| format!(" on {}", c.name)).unwrap_or_default())))
                .child(b("db-rollback".into(), "Roll back").on_click(cx.listener(move |w, _, _, cx| w.db_commit(&c1, false, cx))))
                .child(div().id("db-commit").relative().child(probe("db-commit")).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child("Commit").on_click(cx.listener(move |w, _, _, cx| w.db_commit(&c2, true, cx)))) });
        let msg = tab.msg.clone().map(|(m, err)| div().flex_none().px(px(12.)).py(px(5.)).border_b_1().border_color(t.bd).text_size(px(12.5)).font_family(MONO).text_color(if err { t.red } else { t.mu }).child(m));
        match &tab.kind {
            TabKind::Table { db, table } => {
                let (id1, id2, id3, id4, id5) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
                let view = tab.view;
                let shown = tab.rows.as_ref().and_then(|r| r.as_ref().ok()).map(|r| r.rows.len() as u64).unwrap_or(0);
                let pager = match tab.total { Some(n) if shown > 0 => format!("{}–{} of {}", tab.offset + 1, tab.offset + shown, n), Some(n) => format!("0 of {n}"), None => String::new() };
                let more = tab.rows.as_ref().and_then(|r| r.as_ref().ok()).is_some_and(|r| r.more);
                let edits = tab.edits.len();
                let seg = |v: &'static str, l: &str| { let on = view == v; let i = id.clone(); div().id(SharedString::from(format!("dbv-{v}"))).relative().child(probe(format!("dbv-{v}"))).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(t.mu)).child(l.to_string())
                    .on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == i) { t.view = v; } cx.notify(); })) };
                let filter = tab.filter.clone();
                let toolbar = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(10.)).py(px(7.)).border_b_1().border_color(t.bd)
                    .child(div().flex().p(px(2.)).rounded(px(8.)).bg(t.island2).child(seg("data", "Data")).child(seg("structure", "Structure")).child(seg("ddl", "DDL")))
                    .when(view == "data", |d| d.child(div().flex_1().min_w(px(200.)).when_some(filter, |d, f| d.child(div().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == id1) { t.offset = 0; } w.db_reload(&id1, cx); } })).child(Input::new(&f).small()))))
                        .child(b("db-refresh".into(), "Refresh").on_click(cx.listener(move |w, _, _, cx| w.db_reload(&id2, cx))))
                        .child(div().text_size(px(12.)).text_color(t.fa).child(pager))
                        .child(b("db-prev".into(), "‹").when(tab.offset == 0, |d| d.opacity(0.4)).on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == id3) { if t.offset == 0 { return } t.offset = t.offset.saturating_sub(PAGE as u64); } w.db_reload(&id3, cx); })))
                        .child(b("db-next".into(), "›").when(!more, |d| d.opacity(0.4)).on_click(cx.listener(move |w, _, _, cx| { let go = w.db.tabs.iter().find(|t| t.id == id4).and_then(|t| t.rows.as_ref()).and_then(|r| r.as_ref().ok()).is_some_and(|r| r.more); if !go { return } if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == id4) { t.offset += PAGE as u64; } w.db_reload(&id4, cx); }))));
                let editbar = (edits > 0).then(|| { let (i1, i2) = (id5.clone(), id5.clone());
                    div().flex_none().flex().items_center().gap(px(8.)).px(px(12.)).py(px(6.)).bg(t.blue.opacity(0.1)).border_b_1().border_color(t.blue.opacity(0.35)).text_size(px(13.))
                        .child(div().flex_1().child(format!("{edits} cell{} edited", if edits == 1 { "" } else { "s" })))
                        .child(b("db-discard".into(), "Discard").on_click(cx.listener(move |w, _, _, cx| { if let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == i1) { t.edits.clear(); } cx.notify(); })))
                        .child(div().id("db-submit").relative().child(probe("db-submit")).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().rounded(px(7.)).bg(t.blue).text_color(gpui_kit::white()).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child("Submit").on_click(cx.listener(move |w, _, _, cx| w.db_submit_edits(&i2, cx)))) });
                let body: AnyElement = match view {
                    "structure" => self.db_structure(t, &conn, db, table, cx),
                    "ddl" => div().id("db-ddl").flex_1().min_h_0().overflow_scroll().p(px(14.)).font_family(MONO).text_size(px(12.5)).child(tab.describe.as_ref().map(|d| d.ddl.clone()).unwrap_or_else(|| "Loading…".into())).into_any_element(),
                    _ => self.db_grid(t, &id, true, window, cx),
                };
                div().flex_1().min_h_0().flex().flex_col().children(txbar).child(toolbar).children(editbar).children(msg).child(body).into_any_element()
            }
            TabKind::Console { .. } => {
                let ed = tab.editor.clone().unwrap();
                let (i1, i2, c1, c2, c3) = (id.clone(), id.clone(), conn.clone(), conn.clone(), conn.clone());
                let loading = tab.loading;
                let manual = cfg.as_ref().is_some_and(|c| !c.auto_commit());
                let toolbar = div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(10.)).py(px(7.)).border_b_1().border_color(t.bd)
                    .child(div().id("db-run").relative().child(probe("db-run")).cursor_pointer().h(px(26.)).px(px(12.)).flex().items_center().gap(px(6.)).rounded(px(7.)).bg(t.clay).text_color(t.on_clay).text_size(px(12.5)).font_weight(FontWeight::SEMIBOLD).child(icon("play", 11., t.on_clay)).child("Run").child(div().opacity(0.7).child("⌘⏎"))
                        .on_click(cx.listener(move |w, _, _, cx| w.db_run(&i1, cx))))
                    .when(loading, |d| d.child(b("db-stop".into(), "Stop").on_click(cx.listener(move |w, _, _, cx| w.db_cancel(&c1, cx)))))
                    .child(b("db-explain".into(), "Explain").on_click(cx.listener(move |w, _, _, cx| { let Some(t) = w.db.tabs.iter().find(|t| t.id == i2) else { return }; let Some(ed) = t.editor.clone() else { return }; let sql = { let s = ed.read(cx); safety::statement_at(&s.value(), s.cursor()) }; let tab = i2.clone(); let _ = &c2; w.db_explain(&tab, &sql, cx); })))
                    .child({ let i = id.clone(); b("db-save".into(), "Save").on_click(cx.listener(move |w, _, window, cx| { let inp = cx.new(|cx| InputState::new(window, cx).placeholder("Name, then Enter")); inp.update(cx, |s, cx| s.focus(window, cx)); w.db.saving = Some((i.clone(), inp)); cx.notify(); })) })
                    .child({ let i = id.clone(); let on = self.db.show_history.contains(&id); b("db-history".into(), if on { "Result" } else { "History" }).on_click(cx.listener(move |w, _, _, cx| { if !w.db.show_history.remove(&i) { w.db.show_history.insert(i.clone()); } cx.notify(); })) })
                    .when_some(self.db.saving.clone().filter(|(t, _)| *t == id), |d, (_, inp)| { let i = id.clone(); d.child(div().w(px(220.)).on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" { let n = w.db.saving.as_ref().map(|s| s.1.read(cx).value().to_string()).unwrap_or_default(); w.db_save_query(&i, &n, cx); } else if e.keystroke.key == "escape" { w.db.saving = None; cx.notify(); } })).child(Input::new(&inp).small())) })
                    .child(div().flex_1())
                    .child(div().text_size(px(12.)).text_color(t.fa).child(if manual { "Manual commit: changes wait for Commit" } else { "Auto commit" }))
                    .when_some(cfg.as_ref().map(|c| (c.env, c.name.clone())), |d, (e, n)| d.child(div().px(px(8.)).h(px(22.)).flex().items_center().rounded(px(6.)).bg(env_color(t, e).opacity(0.15)).text_color(env_color(t, e)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(if n.to_lowercase().contains(e.label()) { n } else { format!("{n} · {}", e.label()) })));
                let _ = c3;
                let ide = id.clone();
                div().flex_1().min_h_0().flex().flex_col().children(txbar).child(toolbar)
                    .child(div().h(gpui_kit::relative(0.38)).flex_none().border_b_1().border_color(t.bd).font_family(MONO).text_size(px(13.5))
                        .on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| { if e.keystroke.key == "enter" && e.keystroke.modifiers.platform { cx.stop_propagation(); w.db_run(&ide, cx); } }))
                        .child(Editor::new(&ed).bordered(false).h_full()))
                    .children(msg)
                    .child(if self.db.show_history.contains(&id) { self.db_history(t, &id, &conn, cx) } else if loading { div().flex_1().flex().items_center().justify_center().gap(px(8.)).text_color(t.mu).child(spin(14., t.clay)).child("Running…").into_any_element() } else { self.db_grid(t, &id, false, window, cx) })
                    .into_any_element()
            }
        }
    }
    /// What you ran on this connection: click one to put it back in the console.
    fn db_history(&self, t: &Theme, tab: &str, conn: &str, cx: &mut Context<Self>) -> AnyElement {
        let items: Vec<(String, bool)> = self.db.history.iter().filter(|h| h.0 == conn).map(|h| (h.1.clone(), h.2)).collect();
        if items.is_empty() { return div().flex_1().flex().items_center().justify_center().text_color(t.mu).text_size(px(13.)).child("Nothing run on this connection yet").into_any_element() }
        div().id("db-hist").flex_1().min_h_0().overflow_y_scroll().p(px(6.)).children(items.into_iter().enumerate().map(|(i, (sql, ok))| { let (tb, s2) = (tab.to_string(), sql.clone());
            div().id(SharedString::from(format!("dbhi-{i}"))).relative().child(probe(format!("dbhi-{i}"))).cursor_pointer().px(px(10.)).py(px(6.)).flex().gap(px(8.)).rounded(px(7.)).font_family(MONO).text_size(px(12.5)).hover(|s| s.bg(t.hover))
                .child(div().size(px(6.)).mt(px(6.)).flex_none().rounded(px(3.)).bg(if ok { t.green } else { t.red })).child(div().min_w_0().overflow_hidden().max_h(px(54.)).child(sql))
                .on_click(cx.listener(move |w, _, window, cx| { if let Some(ed) = w.db.tabs.iter().find(|t| t.id == tb).and_then(|t| t.editor.clone()) { ed.update(cx, |s, cx| s.set_value(s2.clone(), window, cx)); } w.db.show_history.remove(&tb); cx.notify(); })) }))
            .into_any_element()
    }
    fn db_explain(&mut self, tab: &str, sql: &str, cx: &mut Context<Self>) {
        let Some(conn) = self.db.tabs.iter().find(|t| t.id == tab).map(|t| t.conn.clone()) else { return };
        if sql.trim().is_empty() { return }
        if let Some(t) = self.db.tabs.iter_mut().find(|t| t.id == tab) { t.msg = Some(("Explaining…".into(), false)); }
        self.db_req(format!("explain\u{1}{tab}"), &conn, DbOp::Explain { sql: sql.to_string() });
        cx.notify();
    }

    fn db_structure(&self, t: &Theme, conn: &str, db: &str, table: &str, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.db.tabs.iter().find(|x| matches!(&x.kind, TabKind::Table { db: a, table: b } if a == db && b == table) && x.conn == conn).and_then(|x| x.describe.clone()) else { return div().p(px(14.)).text_color(t.mu).child("Loading…").into_any_element() };
        let cell = |s: String, w: f32| div().w(px(w)).flex_none().overflow_hidden().whitespace_nowrap().text_ellipsis().child(s);
        let mut col = div().flex().flex_col().gap(px(2.)).p(px(12.)).text_size(px(13.))
            .child(div().flex().gap(px(8.)).text_color(t.fa).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child(cell("COLUMN".into(), 200.)).child(cell("TYPE".into(), 220.)).child(cell("NULL".into(), 60.)).child(cell("KEY".into(), 60.)).child(cell("DEFAULT".into(), 140.)).child(cell("NOTES".into(), 260.)));
        for c in &d.columns { col = col.child(div().flex().gap(px(8.)).py(px(3.)).border_b_1().border_color(t.bd).child(cell(c.name.clone(), 200.).font_weight(FontWeight::MEDIUM)).child(cell(c.ty.clone(), 220.).font_family(MONO).text_size(px(12.))).child(cell(if c.nullable { "yes".into() } else { "no".into() }, 60.)).child(cell(c.key.clone(), 60.)).child(cell(c.default.clone().unwrap_or_default(), 140.)).child(cell(format!("{} {}", c.extra, c.comment).trim().to_string(), 260.).text_color(t.mu))); }
        col = col.child(div().mt(px(14.)).text_color(t.fa).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child("INDEXES"));
        for i in &d.indexes { col = col.child(div().flex().gap(px(8.)).py(px(2.)).child(cell(i.name.clone(), 200.)).child(cell(i.columns.join(", "), 300.).font_family(MONO).text_size(px(12.))).child(div().text_color(t.mu).child(if i.unique { "unique" } else { "" }))); }
        if !d.fks.is_empty() { col = col.child(div().mt(px(14.)).text_color(t.fa).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).child("FOREIGN KEYS")); }
        for (fi, f) in d.fks.iter().enumerate() { let (c1, d1, t1) = (conn.to_string(), db.to_string(), f.table.clone());
            col = col.child(div().flex().gap(px(8.)).py(px(2.)).child(cell(f.columns.join(", "), 200.)).child(div().id(SharedString::from(format!("dbfk-{fi}"))).cursor_pointer().text_color(t.blue).hover(|s| s.underline()).child(format!("→ {}.{}", f.table, f.ref_columns.join(", "))).on_click(cx.listener(move |w, _, window, cx| w.db_open_table(&c1, &d1, &t1, None, window, cx))))); }
        div().id("db-structure").flex_1().min_h_0().overflow_scroll().child(col).into_any_element()
    }

    /// The results grid: only the rows on screen are drawn; click a cell to select it, double-click to edit (tables).
    fn db_grid(&mut self, t: &Theme, tab: &str, editable: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(x) = self.db.tabs.iter().find(|x| x.id == tab) else { return div().into_any_element() };
        let rows = match &x.rows { None => return div().flex_1().flex().items_center().justify_center().text_color(t.mu).text_size(px(13.)).child(if x.loading { "Loading…" } else { "Run a statement to see its result here" }).into_any_element(),
            Some(Err(e)) => return div().flex_1().p(px(14.)).text_color(t.red).text_size(px(13.)).child(e.clone()).into_any_element(),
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
                        let tid3 = tid2.clone(); let tid4 = tid2.clone();
                        let cell = div().id(SharedString::from(format!("dbcell-{r}-{c}"))).w(px(widths2[c])).flex_none().px(px(8.)).flex().items_center().overflow_hidden().whitespace_nowrap().border_r_1().border_color(tt.bd)
                            .when(edited.is_some(), |d| d.bg(tt.blue.opacity(0.14))).when(selected, |d| d.border_1().border_color(tt.clay))
                            .on_click(cx.listener(move |w, e: &gpui_kit::ClickEvent, window, cx| {
                                let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == tid3) else { return };
                                t.sel = Some((r, c));
                                // double-click: edit the cell (tables)
                                if e.click_count() >= 2 && editable { let cur = t.edits.get(&(r, c)).cloned().unwrap_or_else(|| t.rows.as_ref().and_then(|x| x.as_ref().ok()).and_then(|x| x.rows.get(r)).and_then(|x| x[c].clone())).unwrap_or_default();
                                    let inp = cx.new(|cx| { let mut s = InputState::new(window, cx); s.set_value(cur, window, cx); s }); inp.update(cx, |s, cx| s.focus(window, cx)); t.editing = Some((r, c, inp)); }
                                cx.notify();
                            }));
                        match (&editing, selected) {
                            (Some((er, ec, inp)), _) if *er == r && *ec == c => cell.child(div().flex_1().on_key_down(cx.listener(move |w, e: &gpui_kit::KeyDownEvent, _, cx| {
                                let Some(t) = w.db.tabs.iter_mut().find(|t| t.id == tid4) else { return };
                                if e.keystroke.key == "escape" { t.editing = None; cx.notify(); }
                                else if e.keystroke.key == "enter" { if let Some((r, c, inp)) = t.editing.take() { let v = inp.read(cx).value().to_string(); let orig = t.rows.as_ref().and_then(|x| x.as_ref().ok()).and_then(|x| x.rows.get(r)).and_then(|x| x[c].clone()); if Some(v.clone()) != orig { t.edits.insert((r, c), Some(v)); } } cx.notify(); }
                            })).child(Input::new(inp).xsmall().appearance(false))).into_any_element(),
                            _ => match shown { None => cell.child(div().text_color(tt.fa).italic().child("NULL")).into_any_element(), Some(s) => cell.child(div().overflow_hidden().text_ellipsis().child(s.chars().take(300).collect::<String>())).into_any_element() },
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
                    .child(div().id("dbq-cancel").relative().child(probe("dbq-cancel")).child(ghost(t).child("Cancel")).on_click(cx.listener(|w, _, _, cx| { w.db.confirm = None; cx.notify(); })))
                    .child(div().id("dbq-run").relative().child(probe("dbq-run")).child(div().h(px(28.)).px(px(12.)).flex().items_center().rounded(px(8.)).cursor_pointer().bg(if c.danger { t.red } else { t.clay }).text_color(gpui_kit::white()).text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(match c.act { Act::Run => "Run it", Act::Quit => "Quit and roll back", Act::Disconnect(_) => "Disconnect and roll back" }))
                        .on_click(cx.listener(|w, _, _, cx| { if let Some(c) = w.db.confirm.take() { match c.act {
                            Act::Run => { let conn = w.db.tabs.iter().find(|t| t.id == c.tab).map(|t| t.conn.clone()).unwrap_or_default(); w.db_exec(&c.tab, &conn, c.sql, cx); }
                            Act::Quit => { w.db.quit_ok = true; cx.quit(); }
                            Act::Disconnect(id) => w.db_disconnect(&id, cx),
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
            port: inp(c.as_ref().map(|c| c.port().to_string()).unwrap_or("3306".into()), "Port", false, window, cx),
            user: inp(c.as_ref().map(|c| c.user.clone()).unwrap_or("root".into()), "User", false, window, cx),
            pass: inp(String::new(), if editing.is_some() { "Password (empty: keep the saved one)" } else { "Password" }, true, window, cx),
            database: inp(c.as_ref().map(|c| c.database.clone()).unwrap_or_default(), "Database (empty: choose in the panel)", false, window, cx),
            ssh_host: inp(ssh.host.clone(), "SSH host, or a Host from ~/.ssh/config", false, window, cx),
            ssh_user: inp(ssh.user.clone(), "SSH user (empty: from your config)", false, window, cx),
            ssh_port: inp(if ssh.port == 0 { String::new() } else { ssh.port.to_string() }, "22", false, window, cx),
            ssh_key: inp(ssh.key.clone(), "Key file (empty: your ssh-agent / config)", false, window, cx),
            engine: c.as_ref().map(|c| c.engine).unwrap_or_default(), env: c.as_ref().map(|c| c.env).unwrap_or_default(), commit: c.as_ref().and_then(|c| c.auto_commit),
            ssh: c.as_ref().is_some_and(|c| c.ssh.is_some()), allow: c.as_ref().map(|c| c.allow).unwrap_or_default(), global: c.as_ref().is_some_and(|c| c.global), from_here: c.as_ref().is_some_and(|c| c.from_here),
            test: None, testing: false,
        };
        self.db.dlg = Some(d);
        self.open_overlay("dbconn", window, cx);
    }
    fn db_dlg_conn(&self, cx: &gpui_kit::App) -> Option<DbConn> {
        let d = self.db.dlg.as_ref()?;
        let v = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        let name = v(&d.name);
        let ssh = d.ssh.then(|| crate::core::db::tunnel::Ssh { host: v(&d.ssh_host), user: v(&d.ssh_user), port: v(&d.ssh_port).parse().unwrap_or(0), key: v(&d.ssh_key) });
        Some(DbConn { id: d.editing.clone().unwrap_or_else(|| format!("db{}", crate::core::store::uid())), name: if name.is_empty() { format!("{} · {}", v(&d.host), d.env.label()) } else { name }, engine: d.engine, host: v(&d.host), port: v(&d.port).parse().unwrap_or(0), user: v(&d.user), database: v(&d.database), ssh, env: d.env, auto_commit: d.commit, allow: d.allow, from_here: d.from_here, global: d.global, hidden: d.editing.as_ref().and_then(|id| self.db_conn(id)).map(|c| c.hidden).unwrap_or_default() })
    }
    fn db_dlg_test(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.db_dlg_conn(cx) else { return };
        let pass = self.db.dlg.as_ref().map(|d| d.pass.read(cx).value().to_string()).unwrap_or_default();
        if let Some(d) = self.db.dlg.as_mut() { d.testing = true; d.test = None; }
        let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
        // a test connects with what is typed (a fresh connection, closed after)
        let mut tcfg = cfg; tcfg.id = format!("test{}", crate::core::store::uid());
        let id = tcfg.id.clone();
        let remote = crate::core::db::ops::runs_remote(&root, &tcfg);
        if remote {
            let (r2, c2) = (root.clone(), tcfg.clone());
            std::thread::spawn(move || { let _ = crate::core::remote::call(&r2, "db", serde_json::json!({"cfg": c2, "req": DbOp::SetPassword { password: pass }}));
                let r = crate::core::remote::call(&r2, "db", serde_json::json!({"cfg": c2, "req": DbOp::Connect}));
                let _ = crate::core::remote::call(&r2, "db", serde_json::json!({"cfg": c2, "req": DbOp::Disconnect})); let _ = crate::core::remote::call(&r2, "db", serde_json::json!({"cfg": c2, "req": DbOp::SetPassword { password: String::new() }}));
                crate::core::remote::emit_db("test".into(), r); });
        } else {
            crate::core::remote::rt().spawn(async move {
                let r = match crate::core::db::service::connect(tcfg, pass).await { Ok(o) => { let l = o.db.lock().await.databases().await; drop(o); crate::core::db::service::disconnect(&id).await; l.map(|v| serde_json::json!({"databases": v})) } Err(e) => Err(e) };
                crate::core::remote::emit_db("test".into(), r);
            });
        }
        cx.notify();
    }
    fn db_dlg_save(&mut self, cx: &mut Context<Self>) {
        let Some(cfg) = self.db_dlg_conn(cx) else { return };
        if cfg.host.is_empty() { self.flash("A host is needed", cx); return }
        if !cfg.engine.ready() { self.flash(&format!("{} comes in a next version", cfg.engine.label()), cx); return }
        let pass = self.db.dlg.as_ref().map(|d| d.pass.read(cx).value().to_string()).unwrap_or_default();
        let editing = self.db.dlg.as_ref().and_then(|d| d.editing.clone());
        // where it is kept: in every project, or this project
        self.saved.settings.dbs_global.retain(|c| c.id != cfg.id);
        if let Some(p) = self.project_mut() { p.dbs.retain(|c| c.id != cfg.id); }
        if cfg.global { self.saved.settings.dbs_global.push(cfg.clone()); } else if let Some(p) = self.project_mut() { p.dbs.push(cfg.clone()); }
        // the password, in the Keychain of the Mac that connects (kept as it was when left empty while editing)
        if !pass.is_empty() || editing.is_none() { self.db_req("setpw".into(), &cfg.id, DbOp::SetPassword { password: pass }); }
        // settings changed: the next request reconnects with them
        self.db_req("disc".into(), &cfg.id, DbOp::Disconnect);
        self.db.databases.remove(&cfg.id); self.db.expanded.remove(&cfg.id);
        self.db.dlg = None; self.overlay = None; self.persist();
        self.flash(&format!("Saved {}", cfg.name), cx);
        cx.notify();
    }
    fn db_dlg_delete(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.db.dlg.as_ref().and_then(|d| d.editing.clone()) else { return };
        self.db_req("setpw".into(), &id, DbOp::SetPassword { password: String::new() });
        self.db_req("disc".into(), &id, DbOp::Disconnect);
        self.saved.settings.dbs_global.retain(|c| c.id != id);
        if let Some(p) = self.project_mut() { p.dbs.retain(|c| c.id != id); }
        self.db.tabs.retain(|t| t.conn != id); self.db.active = self.db.tabs.last().map(|t| t.id.clone());
        self.db.dlg = None; self.overlay = None; self.persist(); self.flash("Connection removed (and its password)", cx); cx.notify();
    }

    pub fn db_dialog_view(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let Some(d) = self.db.dlg.as_ref() else { return div().into_any_element() };
        let remote_project = self.project().is_some_and(|p| crate::core::remote::is_remote(&p.root));
        let lab = |s: &str| div().w(px(130.)).flex_none().text_size(px(13.)).text_color(t.mu).child(s.to_string());
        let line = |l: &str, el: AnyElement| div().flex().flex_wrap().items_center().gap(px(10.)).py(px(4.)).child(lab(l)).child(div().flex_1().min_w(px(200.)).child(el));
        macro_rules! seg { ($id:expr, $opts:expr, $cur:expr, $set:expr) => {{ let mut s = div().flex().flex_wrap().p(px(2.)).rounded(px(8.)).bg(t.island2);
            for (v, l, ok) in $opts { let on = $cur == v; s = s.child(div().id(SharedString::from(format!("{}-{}", $id, l))).relative().child(probe(format!("{}-{}", $id, l))).cursor_pointer().h(px(24.)).px(px(10.)).flex().items_center().rounded(px(6.)).text_size(px(12.5)).when(on, |d| d.bg(t.island).text_color(t.tx).shadow_sm()).when(!on, |d| d.text_color(if ok { t.mu } else { t.fa }))
                .child(l.to_string()).on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { let f: &dyn Fn(&mut ConnDlg) = &|d: &mut ConnDlg| { let set: &dyn Fn(&mut ConnDlg, _) = &$set; set(d, v); }; f(d); } cx.notify(); }))); }
            s.into_any_element() }} }
        let sw = |id: &str, on: bool| div().id(SharedString::from(id.to_string())).relative().child(probe(id.to_string())).cursor_pointer().w(px(34.)).h(px(20.)).rounded(px(10.)).bg(if on { t.green } else { t.bd2 }).flex().items_center().px(px(2.)).when(on, |d| d.justify_end()).child(div().size(px(16.)).rounded(px(8.)).bg(gpui_kit::white()));
        let allow = d.allow;
        let ok_sw = |id: &'static str, label: &'static str, on: bool, f: fn(&mut crate::core::db::config::Allow)| div().flex().items_center().gap(px(8.)).child(sw(id, on).on_click(cx.listener(move |w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { f(&mut d.allow); } cx.notify(); }))).child(div().text_size(px(13.)).child(label));
        let test = d.test.clone(); let testing = d.testing; let editing = d.editing.is_some();
        let (name, host, port, user, pass, database) = (d.name.clone(), d.host.clone(), d.port.clone(), d.user.clone(), d.pass.clone(), d.database.clone());
        let (sh, su, sp, sk) = (d.ssh_host.clone(), d.ssh_user.clone(), d.ssh_port.clone(), d.ssh_key.clone());
        let (engine, env, commit, ssh, global, from_here) = (d.engine, d.env, d.commit, d.ssh, d.global, d.from_here);
        div().w(fit_w(640.)).max_h(crate::ui::overlays::ov_max(680.)).bg(t.modal).border_1().border_color(t.bd2).rounded(px(16.)).shadow_lg().flex().flex_col().overflow_hidden()
            .child(div().h(px(50.)).flex_none().flex().items_center().gap(px(10.)).px(px(16.)).border_b_1().border_color(t.bd).child(icon("database", 16., t.blue)).child(div().flex_1().font_weight(FontWeight::SEMIBOLD).child(if editing { "Edit connection" } else { "Add a database connection" })).child(kbd(t, "esc")))
            .child(div().id("dbdlg-body").flex_1().min_h_0().overflow_y_scroll().px(px(18.)).py(px(10.)).flex().flex_col()
                .child(line("Database", seg!("dbe", [(Engine::Mariadb, "MariaDB", true), (Engine::Mysql, "MySQL", true), (Engine::Postgres, "PostgreSQL · soon", false), (Engine::Oracle, "Oracle · soon", false)], engine, |d: &mut ConnDlg, v| d.engine = v)))
                .child(line("Name", Input::new(&name).small().into_any_element()))
                .child(line("Host · port", div().flex().gap(px(6.)).child(div().flex_1().child(Input::new(&host).small())).child(div().w(px(80.)).child(Input::new(&port).small())).into_any_element()))
                .child(line("User", Input::new(&user).small().into_any_element()))
                .child(line("Password", Input::new(&pass).small().into_any_element()))
                .child(line("Database", Input::new(&database).small().into_any_element()))
                .child(line("Through SSH", div().flex().items_center().gap(px(8.)).child(sw("dbssh", ssh).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { d.ssh = !d.ssh; } cx.notify(); }))).child(div().text_size(px(12.)).text_color(t.fa).child("uses your ~/.ssh/config, keys and ssh-agent")).into_any_element()))
                .when(ssh, |d| d.child(line("SSH host", Input::new(&sh).small().into_any_element())).child(line("SSH user · port", div().flex().gap(px(6.)).child(div().flex_1().child(Input::new(&su).small())).child(div().w(px(80.)).child(Input::new(&sp).small())).into_any_element())).child(line("SSH key", Input::new(&sk).small().into_any_element()))
                    .child(div().pl(px(140.)).text_size(px(12.)).text_color(t.fa).child("Host and port above are the database as the SSH server sees it (often 127.0.0.1 : 3306).")))
                .child(line("Environment", seg!("dbenv", [(Env::Local, "local", true), (Env::Dev, "dev", true), (Env::Staging, "staging", true), (Env::Prod, "prod", true)], env, |d: &mut ConnDlg, v| d.env = v)))
                .child(line("Commit", seg!("dbcm", [(None, "By environment", true), (Some(true), "Auto", true), (Some(false), "Manual", true)], commit, |d: &mut ConnDlg, v| d.commit = v)))
                .child(div().pl(px(140.)).pb(px(4.)).text_size(px(12.)).text_color(t.fa).child(format!("Now: {} commit{}", if commit.unwrap_or(env.auto_commit()) { "auto" } else { "manual" }, if matches!(env, Env::Staging | Env::Prod) { " · Claude's changes always wait for your Commit here" } else { "" })))
                .child(div().mt(px(8.)).mb(px(4.)).text_size(px(12.)).font_weight(FontWeight::SEMIBOLD).text_color(t.fa).child("WHAT CLAUDE MAY DO HERE"))
                .child(div().flex().flex_wrap().gap(px(16.)).py(px(4.))
                    .child(ok_sw("dba-schema", "See the schema", allow.schema, |a| a.schema = !a.schema))
                    .child(ok_sw("dba-read", "Read data", allow.read, |a| a.read = !a.read))
                    .child(ok_sw("dba-write", "Change data (asks first)", allow.write, |a| a.write = !a.write))
                    .child(ok_sw("dba-ddl", "Change the schema (asks first)", allow.ddl, |a| a.ddl = !a.ddl)))
                .child(div().mt(px(8.)).flex().flex_wrap().gap(px(16.)).py(px(4.))
                    .child(div().flex().items_center().gap(px(8.)).child(sw("dbglobal", global).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { d.global = !d.global; } cx.notify(); }))).child(div().text_size(px(13.)).child("Show in every project")))
                    .when(remote_project, |d| d.child(div().flex().items_center().gap(px(8.)).child(sw("dbhere", from_here).on_click(cx.listener(|w, _, _, cx| { if let Some(d) = w.db.dlg.as_mut() { d.from_here = !d.from_here; } cx.notify(); }))).child(div().text_size(px(13.)).child(if from_here { "Connect from: this Mac" } else { "Connect from: the other Mac" }))))))
            .child(div().flex_none().flex().flex_wrap().items_center().gap(px(8.)).px(px(16.)).py(px(10.)).border_t_1().border_color(t.bd)
                .child(div().relative().child(probe("dbdlg-test-result")).flex_1().min_w(px(160.)).text_size(px(12.5)).text_color(match &test { Some(Ok(_)) => t.green, Some(Err(_)) => t.red, None => t.fa }).child(if testing { "Testing…".to_string() } else { match &test { Some(Ok(s)) => s.clone(), Some(Err(e)) => e.clone(), None => String::new() } }))
                .when(editing, |d| d.child(div().id("dbdlg-delete").relative().child(probe("dbdlg-delete")).child(ghost(t).text_color(t.red).child("Remove")).on_click(cx.listener(|w, _, _, cx| w.db_dlg_delete(cx)))))
                .child(div().id("dbdlg-test").relative().child(probe("dbdlg-test")).child(ghost(t).child("Test")).on_click(cx.listener(|w, _, _, cx| w.db_dlg_test(cx))))
                .child(div().id("dbdlg-save").relative().child(probe("dbdlg-save")).child(primary(t).child("Save")).on_click(cx.listener(|w, _, _, cx| w.db_dlg_save(cx)))))
            .into_any_element()
    }
}

fn short_n(n: u64) -> String { if n >= 1_000_000 { format!("{:.1}M", n as f64 / 1e6) } else if n >= 10_000 { format!("{}k", n / 1000) } else { n.to_string() } }

/// MariaDB's JSON plan in a few words: each table, how it is read, the key used, rows looked at.
pub fn plan_summary(json: &str) -> String {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return json.chars().take(400).collect() };
    let mut out = vec![];
    fn walk(v: &Value, out: &mut Vec<String>) {
        if let Some(t) = v.get("table") {
            let name = t["table_name"].as_str().unwrap_or("?");
            let access = t["access_type"].as_str().unwrap_or("?");
            let key = t["key"].as_str().map(|k| format!(" by {k}")).unwrap_or_default();
            let rows = t["rows"].as_u64().or(t["loops"].as_u64()).map(|r| format!(", ~{r} rows")).unwrap_or_default();
            let scan = if access == "ALL" { " (reads the whole table: an index could help)" } else { "" };
            out.push(format!("{name}: {access}{key}{rows}{scan}"));
        }
        match v { Value::Object(o) => for x in o.values() { walk(x, out) }, Value::Array(a) => for x in a { walk(x, out) }, _ => {} }
    }
    walk(&v, &mut out);
    if out.is_empty() { "No tables read".into() } else { format!("Plan · {}", out.join(" · ")) }
}

/// A readable type for what the server reports (MariaDB/MySQL wire types).
pub fn type_name(t: &str) -> String {
    match t { "longlong" => "bigint", "long" => "int", "short" => "smallint", "tiny" => "tinyint", "int24" => "mediumint", "newdecimal" | "decimal" => "decimal", "var_string" | "varchar" => "varchar",
        "string" => "char", "blob" | "long_blob" | "medium_blob" | "tiny_blob" => "text", "newdate" => "date", x => x }.to_string()
}
