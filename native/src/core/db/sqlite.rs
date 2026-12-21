//! (0.14.0) SQLite: a file on the machine that opens the connection (rusqlite, SQLite compiled in). rusqlite blocks, so
//! the connection sits behind a mutex and every call runs on tokio's blocking threads; a running statement is stopped
//! with SQLite's interrupt handle (the time limit and the Stop button alike).
//! Turso / libSQL: a local libSQL file is a SQLite file (libSQL only adds tables of its own, such as
//! `libsql_vector_meta_shadow`), so it opens and browses here like any other.
use super::config::DbConn;
use super::driver::{Canceller, Col, Column, Describe, ForeignKey, Index, Rows, TableInfo};
use super::safety::Kind;
use rusqlite::fallible_iterator::FallibleIterator;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, InterruptHandle};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

pub struct Lite { conn: Arc<Mutex<Connection>>, stop: Arc<InterruptHandle>, #[allow(dead_code)] pub path: PathBuf }

/// "name" quoted for SQLite.
pub fn q(name: &str) -> String { format!("\"{}\"", name.replace('"', "\"\"")) }
/// 'text' as a SQLite literal.
fn lit(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

/// Does this file start like a SQLite database ("SQLite format 3\0")? For the file tree's "Open in Databases"; an
/// unreadable or short file is simply not one.
#[allow(dead_code)]
pub fn is_sqlite_file(path: &Path) -> bool {
    use std::io::Read;
    let mut b = [0u8; 16];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut b)).is_ok() && &b == b"SQLite format 3\0"
}

/// `~` and `~/…` made the home folder (SQLite and DuckDB files).
pub(crate) fn expand(file: &str) -> PathBuf {
    let f = file.trim();
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    if f == "~" { if let Some(h) = home() { return h } }
    if let Some(rest) = f.strip_prefix("~/") { if let Some(h) = home() { return h.join(rest) } }
    PathBuf::from(f)
}

/// SQLite's errors in plain words, with its own text kept.
pub fn friendly(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("interrupted") { return "Stopped: it ran longer than the time limit (or you cancelled it).".into() }
    if l.contains("database is locked") || l.contains("database is busy") { return format!("The database file is busy: another program is writing to it. ({e})") }
    if l.contains("file is not a database") { return format!("This file is not a SQLite database. ({e})") }
    if l.contains("attempt to write a readonly database") { return format!("The database refuses changes here (read-only). ({e})") }
    e.to_string()
}
fn err(e: rusqlite::Error) -> String { friendly(&e.to_string()) }

/// A value as text (None: NULL); a blob as 0x hex of its first 64 bytes, as the other drivers show binary data.
fn text(v: ValueRef<'_>) -> Option<String> {
    Some(match v {
        ValueRef::Null => return None,
        ValueRef::Integer(i) => i.to_string(),
        ValueRef::Real(f) => f.to_string(),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned(),
        ValueRef::Blob(b) => format!("0x{}", b.iter().take(64).map(|x| format!("{x:02x}")).collect::<String>()),
    })
}
/// A column's type from its first value that is not NULL (SQLite types values, not columns): integer, real, text,
/// blob; text written as an ISO date or time says so, so Tern's chart finds it.
fn class(v: ValueRef<'_>) -> &'static str {
    match v { ValueRef::Null => "", ValueRef::Integer(_) => "integer", ValueRef::Real(_) => "real", ValueRef::Blob(_) => "blob",
        ValueRef::Text(t) => { let d = |b: &[u8]| b.len() >= 10 && b[..10].iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
            if d(t) && t.len() == 10 { "date" } else if d(t) && t.len() >= 16 && (t[10] == b' ' || t[10] == b'T') { "datetime" } else { "text" } } }
}

/// A PRAGMA Claude may read with (no `=`: it only answers).
fn read_pragma(sql: &str) -> bool {
    let w: Vec<String> = sql.split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|x| !x.is_empty()).map(|x| x.to_lowercase()).collect();
    const OK: [&str; 16] = ["table_info", "table_xinfo", "table_list", "index_list", "index_info", "index_xinfo", "foreign_key_list", "foreign_key_check", "database_list", "collation_list",
        "function_list", "compile_options", "integrity_check", "quick_check", "page_count", "page_size"];
    // (review) one statement only, the pragma itself on the list (main.table_info too), never a value set with = or ( ) on another
    let one = super::safety::split(sql).len() == 1 && !sql.trim().trim_end_matches(';').contains(';');
    one && w.first().map(String::as_str) == Some("pragma") && !sql.contains('=') && (w.get(1).is_some_and(|x| OK.contains(&x.as_str())) || (w.get(2).is_some_and(|x| OK.contains(&x.as_str())) && sql.to_lowercase().split_whitespace().nth(1).is_some_and(|x| x.contains('.'))))
}

/// One text (one statement or several), run in order: the rows of the last that has columns, at most `limit`.
fn run_on(c: &Connection, sql: &str, limit: usize) -> Result<Rows, String> {
    let t0 = std::time::Instant::now();
    let insert = super::safety::split(sql).iter().any(|s| matches!(s.verb.as_str(), "INSERT" | "REPLACE"));
    let mut batch = rusqlite::Batch::new(c, sql);
    let mut out = Rows::default(); let mut affected = 0u64; let mut wrote = false;
    while let Some(mut st) = batch.next().map_err(err)? {
        let ro = st.readonly();
        if st.column_count() == 0 {
            st.raw_execute().map_err(err)?;
        } else {
            let names: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
            // the declared type when the column comes from a table; else guessed from its first value
            let decl: Vec<Option<String>> = st.columns().map(|c| c.decl_type().map(str::to_lowercase)).collect();
            let mut found: Vec<&'static str> = vec![""; names.len()];
            let (mut rows, mut more) = (vec![], false);
            {
                let mut rs = st.raw_query();
                while let Some(r) = rs.next().map_err(err)? {
                    // a statement that writes and answers (INSERT … RETURNING) runs to its end; a read stops here
                    if rows.len() >= limit { more = true; if ro { break } else { continue } }
                    let cells: Vec<Option<String>> = (0..names.len()).map(|i| { let v = r.get_ref(i).unwrap_or(ValueRef::Null); if found[i].is_empty() { found[i] = class(v); } text(v) }).collect();
                    rows.push(cells);
                }
            }
            let cols = names.into_iter().enumerate().map(|(i, name)| Col { name, ty: decl.get(i).cloned().flatten().filter(|d| !d.is_empty()).unwrap_or_else(|| found[i].to_string()) }).collect();
            out = Rows { cols, rows, more, ..Default::default() };
        }
        if !ro { affected += c.changes(); wrote = true; }
    }
    out.affected = if wrote { affected } else { 0 };
    out.last_id = (insert && wrote).then(|| c.last_insert_rowid()).filter(|i| *i > 0).map(|i| i as u64);
    out.ms = t0.elapsed().as_millis() as u64;
    Ok(out)
}

impl Lite {
    /// Open the file (a new name in a folder that exists makes a new database, as TablePlus does).
    pub async fn connect(cfg: &DbConn) -> Result<Lite, String> {
        let path = expand(&cfg.file);
        if cfg.file.trim().is_empty() { return Err("Choose the database file".into()) }
        if !path.exists() {
            let folder_ok = path.parent().map(|p| p.as_os_str().is_empty() || p.is_dir()).unwrap_or(false) && path.file_name().is_some();
            if !folder_ok { return Err(format!("No such file: {}", path.display())) }
        } else if path.is_dir() { return Err(format!("That is a folder, not a database file: {}", path.display())) }
        let p = path.clone();
        let conn = tokio::task::spawn_blocking(move || -> Result<Connection, String> {
            let c = Connection::open(&p).map_err(err)?;
            c.busy_timeout(std::time::Duration::from_secs(5)).map_err(err)?;
            // reading the schema tells a file that is not a database at once (not at the first click)
            c.query_row("SELECT count(*) FROM sqlite_master", [], |_| Ok(())).map_err(err)?;
            c.execute_batch("PRAGMA foreign_keys = ON").map_err(err)?;
            Ok(c)
        }).await.map_err(|e| e.to_string())??;
        let stop = Arc::new(conn.get_interrupt_handle());
        Ok(Lite { conn: Arc::new(Mutex::new(conn)), stop, path })
    }
    /// Run `f` on the connection on a blocking thread; `timeout_s` > 0 interrupts it after that time.
    async fn with<T: Send + 'static>(&self, timeout_s: u32, f: impl FnOnce(&Connection) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let c = self.conn.clone();
        // past the limit it interrupts again and again until the call ends (an interrupt before a statement starts is lost)
        let timer = (timeout_s > 0).then(|| { let h = self.stop.clone(); tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_secs(timeout_s as u64)).await; loop { h.interrupt(); tokio::time::sleep(std::time::Duration::from_millis(100)).await; } }) });
        let r = tokio::task::spawn_blocking(move || { let g = c.lock().unwrap_or_else(|p| p.into_inner()); f(&g) }).await.map_err(|e| e.to_string());
        if let Some(t) = timer { t.abort(); }
        r?
    }
    async fn rows_of(&self, sql: String) -> Result<Vec<Vec<Option<String>>>, String> {
        self.with(0, move |c| run_on(c, &sql, usize::MAX).map(|r| r.rows)).await
    }
    /// The open databases: "main" first, then attached ones (and "temp" when it holds something).
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        let r = self.rows_of("PRAGMA database_list".into()).await?;
        let mut v: Vec<String> = r.into_iter().filter_map(|x| x.get(1).cloned().flatten()).filter(|n| n != "temp").collect();
        v.sort_by_key(|n| n != "main");
        Ok(v)
    }
    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> {
        let db = db.to_string();
        self.with(0, move |c| {
            let list = run_on(c, &format!("SELECT name, type FROM {}.sqlite_master WHERE type IN ('table','view') AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name", q(&db)), usize::MAX)?.rows;
            // exact counts only when they are cheap: a few tables in a file that is not big
            let pragma = |p: &str| c.query_row(&format!("PRAGMA {}.{p}", q(&db)), [], |r| r.get::<_, i64>(0)).unwrap_or(i64::MAX / 2);
            let size = pragma("page_count").saturating_mul(pragma("page_size"));
            let count = list.len() <= 30 && size < 256 << 20;
            Ok(list.into_iter().map(|r| {
                let name = r[0].clone().unwrap_or_default(); let view = r[1].as_deref() == Some("view");
                let rows = (count && !view).then(|| c.query_row(&format!("SELECT count(*) FROM {}.{}", q(&db), q(&name)), [], |r| r.get::<_, i64>(0)).ok()).flatten().map(|n| n as u64);
                TableInfo { name, kind: if view { "view".into() } else { "table".into() }, rows, comment: String::new() }
            }).collect())
        }).await
    }
    pub async fn describe(&mut self, db: &str, table: &str) -> Result<Describe, String> {
        let (db, table) = (db.to_string(), table.to_string());
        self.with(0, move |c| {
            let rows = |sql: String| run_on(c, &sql, usize::MAX).map(|r| r.rows);
            let s = |r: &Vec<Option<String>>, i: usize| r.get(i).cloned().flatten().unwrap_or_default();
            let cols = rows(format!("PRAGMA {}.table_xinfo({})", q(&db), lit(&table)))?;
            if cols.is_empty() { return Err(format!("No such table: {table}")) }
            let ddl_rows = rows(format!("SELECT sql FROM {}.sqlite_master WHERE tbl_name = {} AND sql IS NOT NULL ORDER BY CASE type WHEN 'table' THEN 0 WHEN 'view' THEN 0 WHEN 'index' THEN 1 ELSE 2 END, name", q(&db), lit(&table)))?;
            let ddl = ddl_rows.iter().filter_map(|r| r[0].clone()).map(|d| format!("{};", d.trim_end_matches(';'))).collect::<Vec<_>>().join("\n\n");
            let autoinc = ddl.to_uppercase().contains("AUTOINCREMENT");
            let mut indexes: Vec<Index> = vec![];
            for i in rows(format!("PRAGMA {}.index_list({})", q(&db), lit(&table)))? {
                let name = s(&i, 1);
                let cs = rows(format!("PRAGMA {}.index_info({})", q(&db), lit(&name)))?.iter().map(|r| s(r, 2)).collect();
                indexes.push(Index { name, columns: cs, unique: s(&i, 2) == "1" });
            }
            indexes.sort_by(|a, b| a.name.cmp(&b.name));
            let pks = cols.iter().filter(|r| s(r, 5) != "0").count();
            let columns = cols.iter().map(|r| {
                let name = s(r, 1); let pk = s(r, 5) != "0";
                let uni = indexes.iter().any(|i| i.unique && i.columns == [name.clone()]);
                let extra = match s(r, 6).as_str() { "1" => "hidden".to_string(), "2" => "generated".into(), "3" => "generated stored".into(),
                    _ if pk && pks == 1 && s(r, 2).eq_ignore_ascii_case("integer") => if autoinc { "autoincrement".into() } else { "rowid".into() }, _ => String::new() };
                Column { ty: s(r, 2).to_lowercase(), nullable: s(r, 3) == "0" && !(extra == "rowid" || extra == "autoincrement"), key: if pk { "PRI".into() } else if uni { "UNI".into() } else { String::new() }, default: r[4].clone(), extra, comment: String::new(), name }
            }).collect();
            let mut fks: Vec<ForeignKey> = vec![];
            for r in rows(format!("PRAGMA {}.foreign_key_list({})", q(&db), lit(&table)))? {
                let (id, seq, rt, from, to) = (s(&r, 0), s(&r, 1).parse::<usize>().unwrap_or(0), s(&r, 2), s(&r, 3), r[4].clone());
                // a reference without columns points at the other table's primary key (its columns in key order)
                let to = to.unwrap_or_else(|| { let mut pk: Vec<(String, String)> = rows(format!("PRAGMA {}.table_info({})", q(&db), lit(&rt))).unwrap_or_default().iter().filter(|x| s(x, 5) != "0").map(|x| (s(x, 5), s(x, 1))).collect(); pk.sort_by_key(|x| x.0.parse::<u32>().unwrap_or(0)); pk.get(seq).map(|x| x.1.clone()).unwrap_or_default() });
                let name = format!("fk_{table}_{id}");
                match fks.iter_mut().find(|f| f.name == name) { Some(f) => { f.columns.push(from); f.ref_columns.push(to); } None => fks.push(ForeignKey { name, columns: vec![from], table: rt, ref_columns: vec![to] }) }
            }
            Ok(Describe { columns, indexes, fks, ddl })
        }).await
    }
    /// SQLite has no stored procedures or functions of its own.
    pub async fn routines(&mut self, _db: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![]) }
    /// A text as typed in a console (several statements run in order); `timeout_s` interrupts it.
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let sql = sql.to_string();
        self.with(timeout_s, move |c| run_on(c, &sql, limit)).await
    }
    /// Claude's reads: one plain read, the connection kept from writing anything (query_only) while it runs.
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        if !read_pragma(sql) { super::safety::read_only_ok(sql)?; }
        let sql = sql.to_string();
        self.with(timeout_s.max(1), move |c| {
            c.execute_batch("PRAGMA query_only = ON").map_err(err)?;
            let r = run_on(c, &sql, limit);
            let _ = c.execute_batch("PRAGMA query_only = OFF");
            r
        }).await
    }
    pub async fn page(&mut self, db: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        let mut sql = format!("SELECT * FROM {}.{}", q(db), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        if let Some((c, desc)) = order { sql.push_str(&format!(" ORDER BY {} {}", q(c), if desc { "DESC" } else { "ASC" })); }
        sql.push_str(&format!(" LIMIT {} OFFSET {offset}", limit + 1));
        self.run(&sql, limit, 30).await
    }
    pub async fn count(&mut self, db: &str, table: &str, filter: &str) -> Result<u64, String> {
        let mut sql = format!("SELECT count(*) FROM {}.{}", q(db), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        Ok(self.rows_of(sql).await?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok()).unwrap_or(0))
    }
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> {
        let (table, cond) = super::driver::touched_parts(sql)?;
        self.rows_of(format!("SELECT count(*) FROM {table} WHERE {cond}")).await.ok()?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok())
    }
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> {
        let sql = sql.to_string();
        self.with(0, move |c| c.execute_batch(&sql).map_err(err)).await
    }
    /// EXPLAIN QUERY PLAN as an indented tree (what each step reads, and by which index).
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> {
        let st = super::safety::classify(sql);
        if st.kind == Kind::Tx { return Err("A transaction statement has no plan".into()) }
        let r = self.rows_of(format!("EXPLAIN QUERY PLAN {}", sql.trim().trim_end_matches(';'))).await?;
        Ok(plan_tree(&r.iter().map(|x| (x[0].as_deref().unwrap_or("0").parse().unwrap_or(0), x[1].as_deref().unwrap_or("0").parse().unwrap_or(0), x.get(3).cloned().flatten().unwrap_or_default())).collect::<Vec<(i64, i64, String)>>()))
    }
    pub async fn begin(&mut self) -> Result<(), String> { self.exec("BEGIN").await }
    /// Commit or roll back, only when a transaction is open.
    pub async fn end(&mut self, keep: bool) -> Result<(), String> {
        self.with(0, move |c| if c.is_autocommit() { Ok(()) } else { c.execute_batch(if keep { "COMMIT" } else { "ROLLBACK" }).map_err(err) }).await
    }
    pub fn canceller(&self) -> Canceller { let h = self.stop.clone(); Canceller::Own(Arc::new(move || h.interrupt())) }
}

/// EXPLAIN QUERY PLAN's rows (id, parent, detail) as an indented tree.
fn plan_tree(rows: &[(i64, i64, String)]) -> String {
    let mut depth: std::collections::HashMap<i64, usize> = std::collections::HashMap::new();
    rows.iter().map(|(id, parent, detail)| { let d = depth.get(parent).map(|x| x + 1).unwrap_or(0); depth.insert(*id, d); format!("{}{detail}", "  ".repeat(d)) }).collect::<Vec<_>>().join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_pragma_read_is_one_listed_pragma_only() {
        assert!(super::read_pragma("PRAGMA table_info(t)") && super::read_pragma("pragma main.index_list(t)"));
        assert!(!super::read_pragma("PRAGMA table_info(t); PRAGMA query_only(0); DELETE FROM t"), "a read pragma cannot carry others (review 0.14.0)");
        assert!(!super::read_pragma("PRAGMA query_only(0)") && !super::read_pragma("PRAGMA journal_mode = WAL"));
    }
    use super::*;
    fn rt() -> &'static tokio::runtime::Runtime { crate::core::remote::rt() }
    /// A fresh file in the temp folder, removed when dropped.
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp { static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0); Tmp(std::env::temp_dir().join(format!("tern-lite-{tag}-{}-{}.db", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::SeqCst)))) }
    }
    impl Drop for Tmp { fn drop(&mut self) { for x in ["", "-wal", "-shm", "-journal"] { let _ = std::fs::remove_file(format!("{}{x}", self.0.display())); } } }
    fn cfg(p: &Path) -> DbConn { serde_json::from_value(serde_json::json!({"id": "lite", "name": "lite", "engine": "sqlite", "host": "", "file": p.to_string_lossy()})).unwrap() }
    async fn shop(t: &Tmp) -> Lite {
        let mut d = Lite::connect(&cfg(&t.0)).await.unwrap();
        d.exec("CREATE TABLE customers (id INTEGER PRIMARY KEY AUTOINCREMENT, email TEXT NOT NULL UNIQUE, name TEXT DEFAULT 'x');
                CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers(id), total REAL, paid_at DATETIME, raw BLOB);
                CREATE INDEX orders_by_customer ON orders(customer_id);
                CREATE VIEW paid AS SELECT * FROM orders WHERE paid_at IS NOT NULL;
                INSERT INTO customers (email) VALUES ('a@x'), ('b@x'), ('c@x');
                WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 120) INSERT INTO orders (customer_id, total, paid_at, raw) SELECT 1 + i % 3, i * 1.5, CASE WHEN i % 2 = 0 THEN '2026-01-02 03:04:05' END, x'00ff' FROM n;").await.unwrap();
        d
    }

    #[test]
    fn sqlite_browse_tables_describe() {
        let t = Tmp::new("browse");
        rt().block_on(async {
            let mut d = shop(&t).await;
            assert_eq!(d.databases().await.unwrap(), vec!["main".to_string()]);
            let tb = d.tables("main").await.unwrap();
            assert_eq!(tb.iter().map(|x| (x.name.as_str(), x.kind.as_str())).collect::<Vec<_>>(), vec![("customers", "table"), ("orders", "table"), ("paid", "view")], "no sqlite_sequence");
            assert_eq!(tb[1].rows, Some(120), "exact counts on a small file");
            let ds = d.describe("main", "orders").await.unwrap();
            assert_eq!(ds.columns[0].key, "PRI"); assert_eq!(ds.columns[0].extra, "rowid");
            assert_eq!(ds.columns[1].ty, "integer"); assert!(!ds.columns[1].nullable);
            assert!(ds.indexes.iter().any(|i| i.name == "orders_by_customer" && i.columns == ["customer_id"] && !i.unique), "{:?}", ds.indexes);
            assert_eq!(ds.fks.len(), 1); assert_eq!((ds.fks[0].table.as_str(), ds.fks[0].columns[0].as_str(), ds.fks[0].ref_columns[0].as_str()), ("customers", "customer_id", "id"));
            assert!(ds.ddl.starts_with("CREATE TABLE orders") && ds.ddl.contains("CREATE INDEX orders_by_customer"), "{}", ds.ddl);
            let dc = d.describe("main", "customers").await.unwrap();
            assert_eq!(dc.columns[0].extra, "autoincrement"); assert_eq!(dc.columns[1].key, "UNI"); assert_eq!(dc.columns[2].default.as_deref(), Some("'x'"));
            let dv = d.describe("main", "paid").await.unwrap();
            assert!(dv.ddl.starts_with("CREATE VIEW paid"), "{}", dv.ddl);
            assert!(d.describe("main", "nope").await.is_err());
            assert_eq!(d.routines("main").await.unwrap(), vec![]);
            assert!(is_sqlite_file(&t.0)); assert!(!is_sqlite_file(Path::new("/nonexistent/x.db"))); assert!(!is_sqlite_file(Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml").as_path()));
            // an attached database is the next level beside main
            let t2 = Tmp::new("attached");
            d.exec(&format!("ATTACH DATABASE {} AS other; CREATE TABLE other.notes (id INTEGER PRIMARY KEY, body TEXT)", lit(&t2.0.to_string_lossy()))).await.unwrap();
            assert_eq!(d.databases().await.unwrap(), vec!["main".to_string(), "other".to_string()]);
            assert_eq!(d.tables("other").await.unwrap()[0].name, "notes");
            d.exec("DETACH DATABASE other").await.unwrap();
        });
    }

    #[test]
    fn sqlite_run_read_page_count() {
        let t = Tmp::new("run");
        rt().block_on(async {
            let mut d = shop(&t).await;
            let r = d.run("SELECT id, total, paid_at, raw, total * 2 AS dbl, NULL AS empty FROM orders ORDER BY id", 50, 0).await.unwrap();
            assert_eq!(r.rows.len(), 50); assert!(r.more, "capped, more said");
            assert_eq!(r.cols.iter().map(|c| c.ty.as_str()).collect::<Vec<_>>(), vec!["integer", "real", "datetime", "blob", "real", ""], "types from the values (paid_at of row 1 is NULL: row 2 tells)");
            assert_eq!(r.rows[1], vec![Some("2".into()), Some("3".into()), Some("2026-01-02 03:04:05".into()), Some("0x00ff".into()), Some("6".into()), None]);
            let i = d.run("INSERT INTO customers (email) VALUES ('d@x')", 50, 0).await.unwrap();
            assert_eq!((i.affected, i.last_id), (1, Some(4)));
            let u = d.run("UPDATE orders SET total = 0 WHERE customer_id = 2", 50, 0).await.unwrap();
            assert_eq!(u.affected, 40); assert!(u.cols.is_empty());
            // several statements: run in order, the rows of the last that answers
            let m = d.run("UPDATE customers SET name = 'z' WHERE id = 1; SELECT name FROM customers WHERE id = 1", 50, 0).await.unwrap();
            assert_eq!(m.rows, vec![vec![Some("z".to_string())]]);
            assert_eq!(d.rows_touched("DELETE FROM orders WHERE customer_id = 3").await, Some(40));
            // Claude's reads: changes refused, and the connection itself cannot write while it reads
            assert!(d.read("DELETE FROM orders", 10, 5).await.unwrap_err().starts_with("Not a read"));
            assert!(d.read("SELECT 1; DELETE FROM orders", 10, 5).await.is_err());
            assert!(d.read("PRAGMA table_info(orders)", 10, 5).await.unwrap().rows.len() == 5, "PRAGMA reads are reads");
            assert!(d.read("PRAGMA foreign_keys = OFF", 10, 5).await.is_err());
            let guarded = d.with(0, |c| { c.execute_batch("PRAGMA query_only = ON").map_err(err)?; let r = run_on(c, "DELETE FROM orders", 10); c.execute_batch("PRAGMA query_only = OFF").map_err(err)?; Ok(r) }).await.unwrap();
            assert!(guarded.is_err(), "query_only refuses a write");
            assert_eq!(d.read("SELECT count(*) FROM orders", 10, 5).await.unwrap().rows[0][0].as_deref(), Some("120"));
            assert_eq!(d.run("DELETE FROM orders WHERE id = 120", 10, 0).await.unwrap().affected, 1, "writes again after a read");
            // the grid's page: filter, order, offset
            let p = d.page("main", "orders", "customer_id = 1", Some(("id", true)), 5, 10).await.unwrap();
            assert_eq!(p.rows.len(), 10); assert!(p.more);
            assert_eq!(p.rows[0][0].as_deref(), Some("102"), "descending, 5 skipped: 117,114,111,108,105 then 102");
            let last = d.page("main", "orders", "", Some(("id", false)), 110, 50).await.unwrap();
            assert_eq!(last.rows.len(), 9); assert!(!last.more);
            assert_eq!(d.count("main", "orders", "customer_id = 1").await.unwrap(), 39, "40, less id 120 deleted above");
            assert_eq!(d.count("main", "orders", "").await.unwrap(), 119);
            let plan = d.explain("SELECT * FROM orders WHERE customer_id = 1").await.unwrap();
            assert!(plan.contains("orders_by_customer"), "{plan}");
            assert!(d.run("SELEC 1", 10, 0).await.unwrap_err().contains("syntax error"));
        });
    }

    #[test]
    fn sqlite_transactions_and_stop() {
        let t = Tmp::new("tx");
        rt().block_on(async {
            let mut d = shop(&t).await;
            d.end(true).await.unwrap(); // nothing open: nothing sent
            d.begin().await.unwrap();
            d.run("DELETE FROM orders WHERE customer_id = 1", 10, 0).await.unwrap();
            d.end(false).await.unwrap();
            assert_eq!(d.count("main", "orders", "").await.unwrap(), 120, "rolled back");
            d.begin().await.unwrap();
            d.run("DELETE FROM orders WHERE customer_id = 1", 10, 0).await.unwrap();
            d.end(true).await.unwrap();
            assert_eq!(d.count("main", "orders", "").await.unwrap(), 80, "committed");
            // a long query is stopped by the canceller, and by the time limit
            let long = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n";
            let Canceller::Own(stop) = d.canceller() else { panic!("own canceller") };
            let t0 = std::time::Instant::now();
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false)); let d2 = done.clone();
            let stopper = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(300)); while !d2.load(std::sync::atomic::Ordering::SeqCst) { stop(); std::thread::sleep(std::time::Duration::from_millis(100)); } });
            let e = d.run(long, 10, 0).await.unwrap_err();
            done.store(true, std::sync::atomic::Ordering::SeqCst); stopper.join().unwrap();
            assert!(e.starts_with("Stopped"), "{e}"); assert!(t0.elapsed().as_secs() < 10);
            let t0 = std::time::Instant::now();
            assert!(d.run(long, 10, 1).await.unwrap_err().starts_with("Stopped")); assert!(t0.elapsed().as_secs() < 10);
            assert_eq!(d.run("SELECT 1", 10, 0).await.unwrap().rows[0][0].as_deref(), Some("1"), "usable after a stop");
        });
    }

    #[test]
    fn sqlite_files_missing_new_and_not_a_database() {
        rt().block_on(async {
            let e = Lite::connect(&cfg(Path::new("/nonexistent-folder-tern/x.db"))).await.err().unwrap();
            assert_eq!(e, "No such file: /nonexistent-folder-tern/x.db");
            let t = Tmp::new("new");
            assert!(!t.0.exists());
            let mut d = Lite::connect(&cfg(&t.0)).await.unwrap();
            assert!(t.0.exists(), "a new name in a folder that exists: created");
            assert!(d.tables("main").await.unwrap().is_empty());
            let junk = Tmp::new("junk"); std::fs::write(&junk.0, "this is not a database, just text. ".repeat(20)).unwrap();
            let e = Lite::connect(&cfg(&junk.0)).await.err().unwrap();
            assert!(e.starts_with("This file is not a SQLite database"), "{e}");
            assert_eq!(expand("~/x.db"), PathBuf::from(std::env::var("HOME").unwrap()).join("x.db"));
        });
    }

    #[test]
    fn sqlite_plan_tree_indents() {
        assert_eq!(plan_tree(&[(2, 0, "SCAN a".into()), (5, 0, "SEARCH b".into()), (7, 5, "USE INDEX".into())]), "SCAN a\nSEARCH b\n  USE INDEX");
    }
}
