//! (0.14.0) The SQL console's autocompletion (core/db/complete.rs decides what fits where the cursor is): Tern's
//! suggestion list (ui/suggestui.rs), opened as you type and by the Basic Completion key (⌃Space); Enter or Tab accepts; by hand, a single
//! proposal is put in at once. Names come from what the tree knows, columns and
//! the database's own routines are read once in the background (on the connection's machine, through its SSH or Tern
//! machine) and kept per connection and database until ↻ or a schema change Tern runs.
use crate::core::db::complete::{self, Catalog, Dialect, Item, ItemKind, Need, TableCols};
use crate::core::db::config::Engine;
use crate::core::db::driver::{Describe, TableInfo};
use crate::core::db::ops::DbOp;
use crate::ui::db::TabKind;
use crate::ui::shell::Workspace;
use gpui_component::input::CompletionProvider;
use gpui_kit::{Context, Entity, Window};
use std::time::{Duration, Instant};

/// "conn\u{1}db" and "conn\u{1}db\u{1}table": the keys of the caches.
fn k2(conn: &str, db: &str) -> String { format!("{conn}\u{1}{db}") }
fn k3(conn: &str, db: &str, table: &str) -> String { format!("{conn}\u{1}{db}\u{1}{table}") }

pub fn dialect(e: Engine) -> Dialect {
    // (0.14.0) InfluxDB 3's SQL is DataFusion's (PostgreSQL-like); InfluxQL reads the same names
    match e { Engine::Postgres | Engine::Influxdb => Dialect::Pg, Engine::Oracle => Dialect::Ora, Engine::Mssql => Dialect::Mssql, Engine::Sqlite => Dialect::Sqlite, Engine::Duckdb => Dialect::Duck, _ => Dialect::My }
}

/// What the Database view knows of one connection, as completion asks for it.
struct WsCat<'a> { st: &'a crate::ui::db::DbState, conn: &'a str }
impl Catalog for WsCat<'_> {
    fn schemas(&self) -> Option<Vec<String>> { match self.st.databases.get(self.conn) { Some(Ok(v)) => Some(v.clone()), _ => None } }
    fn tables(&self, schema: &str) -> Option<Vec<TableInfo>> { self.st.tables.get(&k2(self.conn, schema)).cloned() }
    fn columns(&self, schema: &str, table: &str) -> Option<TableCols> { self.st.ac_cols.get(&k3(self.conn, schema, table)).cloned() }
    fn routines(&self, schema: &str) -> Option<Vec<(String, String)>> { self.st.ac_routines.get(&k2(self.conn, schema)).cloned() }
}

/// A name as a row of the list (ui/suggestui.rs): it replaces the `before` bytes before the cursor.
pub(crate) fn row_of(i: &Item, before: usize, n: usize) -> crate::core::suggest::Item {
    // (the numbers of LSP's CompletionItemKind)
    let kind = match i.kind { ItemKind::Schema => 9, ItemKind::Table => 22, ItemKind::View => 8, ItemKind::Column => 5, ItemKind::Function => 3, ItemKind::Procedure => 2, ItemKind::Keyword => 14, ItemKind::Join | ItemKind::ColumnList => 15 };
    let detail = match i.kind { ItemKind::Column => format!("column · {}", i.detail), ItemKind::Join => "join · foreign key".into(), _ => i.detail.clone() };
    crate::core::suggest::own(&i.label, &detail, kind, &i.insert, false, before, n)
}

impl Workspace {
    /// A console's editor gets its completion (once, when the console is made).
    pub fn db_attach_completion(&mut self, tab: &str, ed: &Entity<gpui_component::input::EditorState>, cx: &mut Context<Self>) {
        let p: std::rc::Rc<dyn CompletionProvider> = std::rc::Rc::new(crate::ui::suggestui::Typed { ws: cx.weak_entity(), src: crate::ui::suggestui::Src::Console(tab.to_string()), st: ed.downgrade() });
        ed.update(cx, |s, _| s.lsp_mut().completion_provider = Some(p));
    }

    /// The proposals for console `tab` at `offset` of `text`: (where the replaced text starts, the items, whether
    /// something is still loading). What is missing is asked for (once in a while, never twice at once).
    pub fn db_complete(&mut self, tab: &str, text: &str, offset: usize, cx: &mut Context<Self>) -> Option<(usize, Vec<Item>, bool)> {
        let t = self.db.tabs.iter().find(|t| t.id == tab)?;
        let TabKind::Console { db } = &t.kind else { return None };
        let cfg = self.db_conn(&t.conn)?;
        let schema = if db.is_empty() { cfg.default_db() } else { db.clone() };
        let conn = t.conn.clone();
        let cat = WsCat { st: &self.db, conn: &conn };
        // (0.14.0) SQL (and InfluxDB), or the console's own language
        let (start, items, needs) = if cfg.engine.sql() || cfg.engine == Engine::Influxdb { let (ctx, i, n) = complete::complete(text, offset, dialect(cfg.engine), &schema, &cat); (ctx.start, i, n) } else { complete::complete_kind(cfg.engine, text, offset, &schema, &cat) };
        let mut pending = false;
        for n in needs {
            let key = match &n { Need::Schemas => format!("acdbs\u{1}{conn}"), Need::Tables(s) => format!("actables\u{1}{conn}\u{1}{s}"), Need::Columns(s, t) => format!("accols\u{1}{conn}\u{1}{s}\u{1}{t}"), Need::Routines(s) => format!("acrout\u{1}{conn}\u{1}{s}") };
            // a load that failed is asked again after 20 s (never at every key)
            if self.db.ac_failed.get(&key).is_some_and(|t| t.elapsed() < Duration::from_secs(20)) { continue }
            pending = true;
            if self.db.ac_asked.get(&key).is_some_and(|at| at.elapsed() < Duration::from_secs(20)) { continue }
            self.db.ac_asked.insert(key.clone(), Instant::now());
            // a session of its own for names (never waits behind a long statement, never touches a transaction)
            let mut c = cfg.clone(); c.session = Some(format!("{}#meta", cfg.id)); c.schema = None;
            let op = match n { Need::Schemas => DbOp::Databases, Need::Tables(s) => DbOp::Tables { db: s }, Need::Columns(s, t) => DbOp::Describe { db: s, table: t }, Need::Routines(s) => DbOp::Routines { db: s } };
            let root = self.project().map(|p| p.root.clone()).unwrap_or_default();
            crate::core::db::ops::request(key, root, c, op);
        }
        let _ = cx;
        Some((start, items, pending))
    }

    /// An answer to a completion load ("acdbs", "actables", "accols", "acrout").
    pub fn db_on_complete_load(&mut self, parts: &[&str], r: Result<serde_json::Value, String>) {
        let key = parts.join("\u{1}");
        let Ok(v) = r else { self.db.ac_failed.insert(key, Instant::now()); return };
        match parts {
            ["acdbs", conn] => { if !matches!(self.db.databases.get(*conn), Some(Ok(_))) { self.db.databases.insert(conn.to_string(), Ok(v["databases"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default())); } }
            ["actables", conn, db] => { if let Ok(t) = serde_json::from_value::<Vec<TableInfo>>(v) { self.db.tables.entry(k2(conn, db)).or_insert(t); } }
            ["accols", conn, db, table] => { if let Ok(d) = serde_json::from_value::<Describe>(v) { self.db.ac_cols.insert(k3(conn, db, table), TableCols { columns: d.columns, fks: d.fks }); } }
            ["acrout", conn, db] => { if let Ok(r) = serde_json::from_value::<Vec<(String, String)>>(v) { self.db.ac_routines.insert(k2(conn, db), r); } }
            _ => {}
        }
    }

    /// Names known for completion are forgotten (↻, a schema change): read again when next needed.
    pub fn db_forget_names(&mut self, conn: &str) {
        let pre = format!("{conn}\u{1}");
        self.db.ac_cols.retain(|k, _| !k.starts_with(&pre));
        self.db.ac_routines.retain(|k, _| !k.starts_with(&pre));
        let hit = |k: &String| k.split('\u{1}').nth(1) == Some(conn);
        self.db.ac_failed.retain(|k, _| !hit(k));
        self.db.ac_asked.retain(|k, _| !hit(k));
    }

    /// Basic Completion (⌃Space) in the shown console: a single proposal goes in at once, else the list opens.
    pub fn db_complete_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.db_shown() else { return };
        let Some(ed) = self.db.tabs.iter().find(|t| t.id == id).and_then(|t| t.editor.clone()) else { return };
        ed.update(cx, |s, cx| s.focus(window, cx));
        self.sug_now(crate::ui::suggestui::Src::Console(id), &ed, window, cx);
    }
}
