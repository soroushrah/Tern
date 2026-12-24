//! (0.15.0) DuckDB: a file on the machine that opens the connection (or `:memory:`), and SQL over CSV, Parquet and
//! JSON files (`SELECT * FROM 'sales.csv'`, read_csv / read_parquet / read_json), found next to the database file.
//! Its engine is downloaded the first time (core/db/duckget.rs) and called through DuckDB's C API. DuckDB lets a
//! process open a file once: every session on it (the connection's, each console's, Claude's reads) is a connection of
//! its own to one shared database, so each has its own transaction. Calls block, so they run on tokio's blocking
//! threads behind a mutex; a running statement is stopped with DuckDB's interrupt (the time limit and Stop alike).
use super::config::{DbConn, Engine};
use super::driver::{Canceller, Col, Column, Describe, ForeignKey, Index, Rows, TableInfo};
use super::duckget::{self, Api, RawResult, H};
use super::safety::Kind;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};

/// "name" quoted for DuckDB.
fn q(name: &str) -> String { super::pg::q(name) }
/// 'text' as a DuckDB literal.
fn lit(s: &str) -> String { super::pg::lit(s) }

/// DuckDB's errors in plain words, with its own text kept.
pub fn friendly(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("interrupt") { return "Stopped: it ran longer than the time limit (or you cancelled it).".into() }
    if l.contains("could not set lock") || l.contains("conflicting lock") { return format!("The database file is open in another program (DuckDB lets one program at a time change a file). ({e})") }
    if l.contains("not a valid duckdb database") || l.contains("is not a duckdb database") || l.contains("unable to open database") && l.contains("format") {
        return format!("This file is not a DuckDB database. A CSV, Parquet or JSON file is read from a DuckDB database (a new name makes one, or :memory:) with SELECT * FROM 'its path'. ({e})")
    }
    e.trim().to_string()
}

/// One DuckDB database (a file, or a connection's `:memory:`) open in this process, shared by every session on it;
/// closed when the last one goes.
struct Database { api: &'static Api, db: H }
// SAFETY: DuckDB's database object is made for use from many threads (each session has its own connection)
unsafe impl Send for Database {}
unsafe impl Sync for Database {}
impl Drop for Database { fn drop(&mut self) { unsafe { (self.api.close)(&mut self.db) } } }
static DATABASES: Mutex<Option<HashMap<String, Weak<Database>>>> = Mutex::new(None);

/// A session: a connection of its own (its own transaction), its database kept open while it lives.
struct Session { api: &'static Api, conn: H, _db: Arc<Database> }
// SAFETY: one thread at a time uses the connection (Duck's mutex); duckdb_interrupt is made to be called from another
unsafe impl Send for Session {}
unsafe impl Sync for Session {}
impl Drop for Session { fn drop(&mut self) { unsafe { (self.api.disconnect)(&mut self.conn) } } }

/// One statement prepared on a session, destroyed when dropped (DuckDB wants that even when preparing failed).
struct Prepared<'a> { s: &'a Session, p: H }
impl Drop for Prepared<'_> { fn drop(&mut self) { unsafe { (self.s.api.destroy_prepare)(&mut self.p) } } }
/// A result, destroyed when dropped.
struct Res<'a> { api: &'a Api, r: RawResult }
impl Drop for Res<'_> { fn drop(&mut self) { unsafe { (self.api.destroy_result)(&mut self.r) } } }

impl Session {
    fn prepare(&self, sql: &str) -> Result<(Prepared<'_>, i32), String> {
        let t = duckget::c(sql)?;
        let mut p: H = std::ptr::null_mut();
        let ok = unsafe { (self.api.prepare)(self.conn, t.as_ptr(), &mut p) } == 0;
        let st = Prepared { s: self, p };
        if !ok { return Err(friendly(&duckget::text(unsafe { (self.api.prepare_error)(st.p) }))) }
        let kind = unsafe { (self.api.statement_type)(st.p) };
        Ok((st, kind))
    }
    fn execute<'a>(&'a self, p: &Prepared<'a>) -> Result<Res<'a>, String> {
        let mut r = Res { api: self.api, r: RawResult::default() };
        if unsafe { (self.api.execute)(p.p, &mut r.r) } != 0 { return Err(friendly(&duckget::text(unsafe { (self.api.result_error)(&mut r.r) }))) }
        Ok(r)
    }
    /// One statement: its rows (at most `limit`, `more` said), or the rows it changed. A query is asked for one row more
    /// than shown (DuckDB never reads past it: a big Parquet file is not read whole for a page).
    fn one(&self, sql: &str, limit: usize) -> Result<Rows, String> {
        let t0 = std::time::Instant::now();
        let (p, kind) = self.prepare(sql)?;
        // the cap as a query around it, on lines of their own (a comment at its end stays a comment); one that cannot be
        // wrapped runs as written
        let capped = (kind == duckget::STATEMENT_SELECT && limit < usize::MAX).then(|| self.prepare(&format!("SELECT * FROM (\n{}\n) LIMIT {}", sql.trim().trim_end_matches(';'), limit + 1)).ok()).flatten();
        let mut r = self.execute(capped.as_ref().map(|x| &x.0).unwrap_or(&p))?;
        let a = self.api;
        let rr = &mut r.r as *mut RawResult;
        let answers = unsafe { (a.result_return_type)(*rr) } == 3;
        let mut out = Rows::default();
        if answers {
            let n = unsafe { (a.column_count)(rr) };
            out.cols = (0..n).map(|i| Col { name: duckget::text(unsafe { (a.column_name)(rr, i) }), ty: duckget::type_name(unsafe { (a.column_type)(rr, i) }).into() }).collect();
            let rows = unsafe { (a.row_count)(rr) };
            let take = (rows as usize).min(limit);
            out.more = rows as usize > limit;
            out.rows = (0..take as u64).map(|row| (0..n).map(|col| unsafe {
                if (a.value_is_null)(rr, col, row) { return None }
                let v = (a.value_varchar)(rr, col, row);
                let s = duckget::text(v); (a.free)(v.cast()); Some(s)
            }).collect()).collect();
        } else {
            out.affected = unsafe { (a.rows_changed)(rr) };
        }
        out.ms = t0.elapsed().as_millis() as u64;
        Ok(out)
    }
    /// A text as typed (one statement or several, split as Tern's safety rules see them), run in order: the rows of the
    /// last that answers with rows, the changes counted.
    fn run(&self, sql: &str, limit: usize) -> Result<Rows, String> {
        let t0 = std::time::Instant::now();
        let mut out = Rows::default(); let mut affected = 0u64;
        for st in super::safety::split_for(Engine::Duckdb, sql) {
            let r = self.one(&st.text, limit)?;
            affected += r.affected;
            if !r.cols.is_empty() { out = r; }
        }
        out.affected = if out.cols.is_empty() { affected } else { out.affected };
        out.ms = t0.elapsed().as_millis() as u64;
        Ok(out)
    }
    fn rows(&self, sql: &str) -> Result<Vec<Vec<Option<String>>>, String> { self.one(sql, usize::MAX).map(|r| r.rows) }
}

/// Open the shared database for this file (or connection's `:memory:`), or the one already open.
fn database(api: &'static Api, key: String, path: &str) -> Result<Arc<Database>, String> {
    let mut g = DATABASES.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
    if let Some(d) = m.get(&key).and_then(Weak::upgrade) { return Ok(d) }
    let p = duckget::c(path)?;
    let (mut db, mut err): (H, *mut std::ffi::c_char) = (std::ptr::null_mut(), std::ptr::null_mut());
    // (review 0.15.0) no extension is installed or loaded by itself: a "read" such as read_csv('https://…') would
    // otherwise download and load httpfs and reach the network; INSTALL / LOAD stay the person's (schema changes)
    let mut cfg: H = std::ptr::null_mut();
    if unsafe { (api.create_config)(&mut cfg) } != 0 { return Err("DuckDB's settings could not be made".into()) }
    for (k, v) in [("autoinstall_known_extensions", "false"), ("autoload_known_extensions", "false")] {
        let (k, v) = (duckget::c(k)?, duckget::c(v)?);
        unsafe { (api.set_config)(cfg, k.as_ptr(), v.as_ptr()); }
    }
    let opened = unsafe { (api.open_ext)(p.as_ptr(), &mut db, cfg, &mut err) };
    unsafe { (api.destroy_config)(&mut cfg); }
    if opened != 0 {
        let e = duckget::text(err); if !err.is_null() { unsafe { (api.free)(err.cast()) } }
        return Err(friendly(&e))
    }
    let d = Arc::new(Database { api, db });
    m.retain(|_, w| w.strong_count() > 0);
    m.insert(key, Arc::downgrade(&d));
    Ok(d)
}

pub struct Duck { s: Arc<Session>, busy: Arc<Mutex<()>>, #[allow(dead_code)] pub path: PathBuf }
impl Duck {
    /// Open the file (a new name in a folder that exists makes a new database, as SQLite does), or `:memory:`.
    pub async fn connect(cfg: &DbConn) -> Result<Duck, String> {
        let file = cfg.file.trim();
        if file.is_empty() { return Err("Choose the database file (or :memory:)".into()) }
        let memory = file == ":memory:";
        let path = if memory { PathBuf::from(file) } else { super::sqlite::expand(file) };
        if !memory {
            if !path.exists() {
                let folder_ok = path.parent().map(|p| p.as_os_str().is_empty() || p.is_dir()).unwrap_or(false) && path.file_name().is_some();
                if !folder_ok { return Err(format!("No such file: {}", path.display())) }
            } else if path.is_dir() { return Err(format!("That is a folder, not a database file: {}", path.display())) }
        }
        // the same file is one database whichever connection opens it; each connection's :memory: its own
        let key = if memory { format!(":memory:{}", cfg.id) } else { std::fs::canonicalize(path.parent().unwrap_or(&path)).map(|d| d.join(path.file_name().unwrap_or_default())).unwrap_or(path.clone()).to_string_lossy().to_string() };
        let (p, folder) = (path.to_string_lossy().to_string(), path.parent().filter(|_| !memory).map(|d| d.to_string_lossy().to_string()));
        let s = tokio::task::spawn_blocking(move || -> Result<Session, String> {
            let api = duckget::api()?;
            let db = database(api, key, &p)?;
            let mut conn: H = std::ptr::null_mut();
            if unsafe { (api.connect)(db.db, &mut conn) } != 0 { return Err("DuckDB could not open a connection to the database".into()) }
            let s = Session { api, conn, _db: db };
            // a CSV, Parquet or JSON file next to the database is found by its name alone
            if let Some(f) = folder.filter(|f| !f.is_empty()) { s.one(&format!("SET file_search_path = {}", lit(&f)), 0)?; }
            Ok(s)
        }).await.map_err(|e| e.to_string())??;
        Ok(Duck { s: Arc::new(s), busy: Arc::new(Mutex::new(())), path })
    }
    /// Run `f` on the session on a blocking thread; `timeout_s` > 0 interrupts it after that time.
    async fn with<T: Send + 'static>(&self, timeout_s: u32, f: impl FnOnce(&Session) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let (s, busy) = (self.s.clone(), self.busy.clone());
        // past the limit it interrupts again and again until the call ends (an interrupt before a statement starts is lost)
        let timer = (timeout_s > 0).then(|| { let s2 = self.s.clone(); tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_secs(timeout_s as u64)).await; loop { unsafe { (s2.api.interrupt)(s2.conn) }; tokio::time::sleep(std::time::Duration::from_millis(100)).await; } }) });
        let r = tokio::task::spawn_blocking(move || { let _g = busy.lock().unwrap_or_else(|p| p.into_inner()); f(&s) }).await.map_err(|e| e.to_string());
        if let Some(t) = timer { t.abort(); }
        r?
    }
    async fn rows_of(&self, sql: String) -> Result<Vec<Vec<Option<String>>>, String> { self.with(0, move |s| s.rows(&sql)).await }
    /// The schemas of the database ("main" first).
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        let r = self.rows_of("SELECT schema_name FROM duckdb_schemas() WHERE database_name = current_database() AND schema_name NOT IN ('information_schema', 'pg_catalog') ORDER BY schema_name <> 'main', schema_name".into()).await?;
        Ok(r.into_iter().filter_map(|x| x.into_iter().next().flatten()).collect())
    }
    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> {
        let d = lit(db);
        let r = self.rows_of(format!("SELECT table_name, 'table', estimated_size, comment FROM duckdb_tables() WHERE database_name = current_database() AND schema_name = {d}
            UNION ALL SELECT view_name, 'view', NULL, comment FROM duckdb_views() WHERE database_name = current_database() AND schema_name = {d} AND NOT internal ORDER BY 1")).await?;
        Ok(r.into_iter().map(|x| TableInfo { name: x[0].clone().unwrap_or_default(), kind: x[1].clone().unwrap_or_default(), rows: x[2].as_deref().and_then(|n| n.parse().ok()), comment: x[3].clone().unwrap_or_default() }).collect())
    }
    pub async fn describe(&mut self, db: &str, table: &str) -> Result<Describe, String> {
        let (d, t) = (lit(db), lit(table));
        self.with(0, move |s| {
            let where_ = format!("database_name = current_database() AND schema_name = {d} AND table_name = {t}");
            let cols = s.rows(&format!("SELECT column_name, lower(data_type), is_nullable, column_default, comment FROM duckdb_columns() WHERE {where_} ORDER BY column_index"))?;
            if cols.is_empty() { return Err(format!("No such table: {}", t.trim_matches('\''))) }
            // a list of names as one text (a separator no name has)
            let cons = s.rows(&format!("SELECT constraint_type, array_to_string(constraint_column_names, chr(31)), referenced_table, array_to_string(referenced_column_names, chr(31)), constraint_name FROM duckdb_constraints() WHERE {where_} ORDER BY constraint_index"))?;
            let names = |x: &Option<String>| x.as_deref().unwrap_or("").split('\u{1f}').filter(|n| !n.is_empty()).map(str::to_string).collect::<Vec<_>>();
            let key_of = |c: &str| cons.iter().filter(|k| names(&k[1]).iter().any(|n| n == c)).filter_map(|k| match k[0].as_deref() { Some("PRIMARY KEY") => Some("PRI"), Some("UNIQUE") => Some("UNI"), _ => None }).min_by_key(|k| *k != "PRI").unwrap_or("").to_string();
            let columns = cols.iter().map(|c| { let name = c[0].clone().unwrap_or_default(); Column { key: key_of(&name), ty: c[1].clone().unwrap_or_default(), nullable: c[2].as_deref() != Some("false"), default: c[3].clone(), extra: String::new(), comment: c[4].clone().unwrap_or_default(), name } }).collect();
            let fks = cons.iter().filter(|k| k[0].as_deref() == Some("FOREIGN KEY")).map(|k| ForeignKey { name: k[4].clone().unwrap_or_default(), columns: names(&k[1]), table: k[2].clone().unwrap_or_default(), ref_columns: names(&k[3]) }).collect();
            let idx = s.rows(&format!("SELECT index_name, is_unique, sql FROM duckdb_indexes() WHERE {where_} ORDER BY index_name"))?;
            // an index's columns from its own SQL: CREATE [UNIQUE] INDEX name ON table(a, b)
            let cols_of = |sql: &str| sql.rsplit_once('(').map(|(_, r)| r.trim_end().trim_end_matches(';').trim_end_matches(')').split(',').map(|x| x.trim().trim_matches('"').to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
            let indexes = idx.iter().map(|i| Index { name: i[0].clone().unwrap_or_default(), unique: i[1].as_deref() == Some("true"), columns: cols_of(i[2].as_deref().unwrap_or("")) }).collect();
            let ddl = s.rows(&format!("SELECT sql FROM duckdb_tables() WHERE {where_} UNION ALL SELECT sql FROM duckdb_views() WHERE database_name = current_database() AND schema_name = {d} AND view_name = {t} UNION ALL SELECT sql FROM duckdb_indexes() WHERE {where_} AND sql IS NOT NULL"))?
                .into_iter().filter_map(|r| r.into_iter().next().flatten()).map(|x| format!("{};", x.trim().trim_end_matches(';'))).collect::<Vec<_>>().join("\n\n");
            Ok(Describe { columns, indexes, fks, ddl })
        }).await
    }
    /// The schema's own macros (DuckDB's functions written in SQL), for completion.
    pub async fn routines(&mut self, db: &str) -> Result<Vec<(String, String)>, String> {
        let r = self.rows_of(format!("SELECT DISTINCT function_name, 'MACRO' FROM duckdb_functions() WHERE NOT internal AND database_name = current_database() AND schema_name = {} AND function_type IN ('macro', 'table_macro') ORDER BY 1 LIMIT 5000", lit(db))).await?;
        Ok(r.into_iter().map(|x| (x[0].clone().unwrap_or_default(), x[1].clone().unwrap_or_default())).collect())
    }
    /// A text as typed in a console (several statements run in order); `timeout_s` interrupts it.
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let sql = sql.to_string();
        self.with(timeout_s, move |s| s.run(&sql, limit)).await
    }
    /// Claude's reads: one statement that Tern's rules and DuckDB's own parser both call a read (a query: SELECT, FROM,
    /// WITH, DESCRIBE, SHOW, SUMMARIZE, PIVOT), run in a transaction rolled back after.
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let one = super::safety::read_only_for(Engine::Duckdb, sql)?;
        self.with(timeout_s.max(1), move |s| {
            let (_, kind) = s.prepare(&one.text)?;
            if kind != duckget::STATEMENT_SELECT { return Err(format!("Not a read ({}): it needs permission to change data", one.verb)) }
            s.one("BEGIN TRANSACTION", 0)?;
            let r = s.one(&one.text, limit);
            let _ = s.one("ROLLBACK", 0);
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
        self.with(0, move |s| s.run(&sql, 0).map(|_| ())).await
    }
    /// DuckDB's plan, as it draws it (a tree of boxes: what each step reads, filters and joins).
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> {
        let st = super::safety::classify_for(Engine::Duckdb, sql);
        if st.kind == Kind::Tx { return Err("A transaction statement has no plan".into()) }
        let r = self.rows_of(format!("EXPLAIN {}", sql.trim().trim_end_matches(';'))).await?;
        Ok(r.into_iter().filter_map(|x| x.get(1).cloned().flatten()).collect::<Vec<_>>().join("\n"))
    }
    pub async fn begin(&mut self) -> Result<(), String> { self.exec("BEGIN TRANSACTION").await }
    /// Commit or roll back; nothing open is nothing to do.
    pub async fn end(&mut self, keep: bool) -> Result<(), String> {
        match self.exec(if keep { "COMMIT" } else { "ROLLBACK" }).await {
            Err(e) if e.to_lowercase().contains("no transaction is active") => Ok(()),
            r => r,
        }
    }
    pub fn canceller(&self) -> Canceller { let s = self.s.clone(); Canceller::Own(Arc::new(move || unsafe { (s.api.interrupt)(s.conn) })) }
}

#[cfg(test)]
mod tests {
    //! A real DuckDB file, only where DuckDB's engine is here: TERN_DUCKDB_LIB naming a libduckdb (CI does not have
    //! one), or Tern's own copy already downloaded. Skipped (said, and passing) otherwise: never relying on this
    //! machine's setup.
    use super::*;
    fn rt() -> &'static tokio::runtime::Runtime { crate::core::remote::rt() }
    fn engine_here() -> bool {
        if duckget::installed() { return true }
        // CI: Tern's own download of the pinned engine (its checksum checked), so the driver is tested there too
        if std::env::var("TERN_DUCKDB_DOWNLOAD").is_ok() { if let Err(e) = duckget::install(&crate::core::installs::Permit::test(), &std::sync::atomic::AtomicBool::new(false), &|_| {}) { panic!("DuckDB's engine could not be downloaded: {e}") } return duckget::installed() }
        eprintln!("DuckDB's engine is not here (set TERN_DUCKDB_LIB to a libduckdb to run this test): skipped");
        false
    }
    struct Tmp(PathBuf);
    impl Tmp { fn new(tag: &str) -> Tmp { let d = std::env::temp_dir().join(format!("tern-duck-{tag}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); Tmp(d) } }
    impl Drop for Tmp { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); } }
    fn cfg(id: &str, file: &str) -> DbConn { serde_json::from_value(serde_json::json!({"id": id, "name": id, "engine": "duckdb", "host": "", "file": file})).unwrap() }
    async fn shop(t: &Tmp) -> Duck {
        let mut d = Duck::connect(&cfg("duck", &t.0.join("shop.duckdb").to_string_lossy())).await.unwrap();
        d.exec("CREATE TABLE customers (id INTEGER PRIMARY KEY, email VARCHAR NOT NULL UNIQUE, name VARCHAR DEFAULT 'x');
                CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers(id), total DOUBLE, paid_at TIMESTAMP);
                CREATE INDEX orders_by_customer ON orders(customer_id);
                CREATE VIEW paid AS SELECT * FROM orders WHERE paid_at IS NOT NULL;
                CREATE MACRO twice(x) AS x * 2;
                INSERT INTO customers (id, email) VALUES (1, 'a@x'), (2, 'b@x'), (3, 'c@x');
                INSERT INTO orders SELECT i, 1 + i % 3, i * 1.5, CASE WHEN i % 2 = 0 THEN TIMESTAMP '2026-01-02 03:04:05' + to_hours(i) END FROM range(1, 121) t(i);").await.unwrap();
        d
    }

    /// Tables, views, columns, keys, indexes, foreign keys and macros, read from DuckDB's own catalog.
    #[test]
    fn duckdb_browse_tables_describe() {
        if !engine_here() { return }
        let t = Tmp::new("browse");
        rt().block_on(async {
            let mut d = shop(&t).await;
            assert_eq!(d.databases().await.unwrap(), vec!["main".to_string()]);
            let tb = d.tables("main").await.unwrap();
            assert_eq!(tb.iter().map(|x| (x.name.as_str(), x.kind.as_str())).collect::<Vec<_>>(), vec![("customers", "table"), ("orders", "table"), ("paid", "view")]);
            assert_eq!(tb[1].rows, Some(120));
            let ds = d.describe("main", "orders").await.unwrap();
            assert_eq!((ds.columns[0].name.as_str(), ds.columns[0].key.as_str(), ds.columns[0].nullable), ("id", "PRI", false));
            assert_eq!((ds.columns[1].ty.as_str(), ds.columns[1].nullable), ("integer", false));
            assert_eq!(ds.columns[3].ty, "timestamp");
            assert!(ds.indexes.iter().any(|i| i.name == "orders_by_customer" && i.columns == ["customer_id"] && !i.unique), "{:?}", ds.indexes);
            assert_eq!(ds.fks.len(), 1, "{:?}", ds.fks);
            assert_eq!((ds.fks[0].table.as_str(), ds.fks[0].columns[0].as_str(), ds.fks[0].ref_columns[0].as_str()), ("customers", "customer_id", "id"));
            assert!(ds.ddl.starts_with("CREATE TABLE orders") && ds.ddl.contains("CREATE INDEX orders_by_customer"), "{}", ds.ddl);
            let dc = d.describe("main", "customers").await.unwrap();
            assert_eq!(dc.columns[1].key, "UNI"); assert_eq!(dc.columns[2].default.as_deref(), Some("'x'"));
            assert!(d.describe("main", "paid").await.unwrap().ddl.to_uppercase().starts_with("CREATE VIEW PAID"));
            assert!(d.describe("main", "nope").await.is_err());
            assert_eq!(d.routines("main").await.unwrap(), vec![("twice".to_string(), "MACRO".to_string())]);
        });
    }

    /// Queries (capped, typed), changes counted, several statements, CSV / Parquet / JSON files by their name, the
    /// grid's pages, Claude's reads (only what DuckDB calls a query), explain.
    #[test]
    fn duckdb_run_read_files_page_count() {
        if !engine_here() { return }
        let t = Tmp::new("run");
        rt().block_on(async {
            let mut d = shop(&t).await;
            let r = d.run("SELECT id, total, paid_at, NULL AS empty FROM orders ORDER BY id DESC", 50, 0).await.unwrap();
            assert_eq!(r.rows.len(), 50); assert!(r.more, "capped, more said");
            assert_eq!(r.rows[0][0].as_deref(), Some("120"), "the order kept under the cap");
            assert_eq!(r.cols.iter().map(|c| c.ty.as_str()).collect::<Vec<_>>(), vec!["integer", "double", "timestamp", "null"]);
            assert_eq!(r.rows[0][2].as_deref(), Some("2026-01-07 03:04:05")); assert_eq!(r.rows[0][3], None);
            assert_eq!(d.run("SELECT 1 AS a LIMIT 1", 50, 0).await.unwrap().rows.len(), 1);
            let u = d.run("UPDATE orders SET total = 0 WHERE customer_id = 2", 50, 0).await.unwrap();
            assert_eq!(u.affected, 40); assert!(u.cols.is_empty());
            let m = d.run("UPDATE customers SET name = 'z' WHERE id = 1; SELECT name FROM customers WHERE id = 1", 50, 0).await.unwrap();
            assert_eq!(m.rows, vec![vec![Some("z".to_string())]]);
            assert_eq!(d.rows_touched("DELETE FROM orders WHERE customer_id = 3").await, Some(40));
            // files next to the database, by their name alone
            std::fs::write(t.0.join("sales.csv"), "day,amount\n2026-01-01,10\n2026-01-02,12\n").unwrap();
            std::fs::write(t.0.join("events.json"), "[{\"kind\":\"a\",\"n\":1},{\"kind\":\"b\",\"n\":2}]").unwrap();
            assert_eq!(d.run("SELECT sum(amount) FROM 'sales.csv'", 50, 0).await.unwrap().rows[0][0].as_deref(), Some("22"));
            assert_eq!(d.run("SELECT count(*) FROM read_csv_auto('sales.csv')", 50, 0).await.unwrap().rows[0][0].as_deref(), Some("2"));
            assert_eq!(d.run("SELECT max(n) FROM read_json_auto('events.json')", 50, 0).await.unwrap().rows[0][0].as_deref(), Some("2"));
            // (a file written goes where its path says: a full path, as DuckDB takes it)
            d.exec(&format!("COPY (SELECT * FROM 'sales.csv') TO {} (FORMAT parquet)", lit(&t.0.join("sales.parquet").to_string_lossy()))).await.unwrap();
            assert_eq!(d.run("SELECT count(*) FROM read_parquet('sales.parquet')", 50, 0).await.unwrap().rows[0][0].as_deref(), Some("2"));
            // Claude's reads: a query only, never a change, whatever DuckDB statement it is
            assert!(d.read("DELETE FROM orders", 10, 5).await.unwrap_err().starts_with("Not a read"));
            assert!(d.read("SELECT 1; DELETE FROM orders", 10, 5).await.is_err());
            for w in ["COPY orders TO 'out.csv'", "ATTACH 'other.duckdb' AS o", "INSTALL httpfs", "LOAD httpfs", "EXPORT DATABASE 'dump'", "SET threads = 1", "CHECKPOINT", "PRAGMA enable_profiling"] {
                assert!(d.read(w, 10, 5).await.is_err(), "{w} is not a read");
            }
            assert!(!t.0.join("out.csv").exists() && !t.0.join("dump").exists() && !t.0.join("other.duckdb").exists());
            for r in ["DESCRIBE orders", "SHOW TABLES", "SUMMARIZE orders", "FROM orders LIMIT 2", "SELECT * FROM 'sales.csv'"] {
                assert!(d.read(r, 10, 5).await.is_ok(), "{r} is a read: {:?}", d.read(r, 10, 5).await);
            }
            assert_eq!(d.read("SELECT count(*) FROM orders", 10, 5).await.unwrap().rows[0][0].as_deref(), Some("120"));
            // the grid's page: filter, order, offset
            let p = d.page("main", "orders", "customer_id = 1", Some(("id", true)), 5, 10).await.unwrap();
            assert_eq!(p.rows.len(), 10); assert!(p.more);
            assert_eq!(p.rows[0][0].as_deref(), Some("105"), "descending, 5 skipped: 120,117,114,111,108 then 105");
            let last = d.page("main", "orders", "", Some(("id", false)), 110, 50).await.unwrap();
            assert_eq!(last.rows.len(), 10); assert!(!last.more);
            assert_eq!(d.count("main", "orders", "customer_id = 1").await.unwrap(), 40);
            let plan = d.explain("SELECT * FROM orders WHERE customer_id = 1").await.unwrap();
            assert!(plan.to_lowercase().contains("orders"), "{plan}");
            assert!(d.run("SELEC 1", 10, 0).await.unwrap_err().to_lowercase().contains("syntax error"));
        });
    }

    /// Changes wait in DuckDB's own transaction until Commit; each session has its own (one database shared); a long
    /// query is stopped by Stop and by the time limit; a file that is not a database says so.
    #[test]
    fn duckdb_transactions_sessions_and_stop() {
        if !engine_here() { return }
        let t = Tmp::new("tx");
        rt().block_on(async {
            let mut d = shop(&t).await;
            d.end(true).await.unwrap(); // nothing open: nothing to do
            d.begin().await.unwrap();
            d.run("DELETE FROM orders WHERE customer_id = 1", 10, 0).await.unwrap();
            // another session on the same file (a console, Claude's reads): its own connection, not this transaction
            let mut other = Duck::connect(&cfg("duck2", &t.0.join("shop.duckdb").to_string_lossy())).await.unwrap();
            assert_eq!(other.count("main", "orders", "").await.unwrap(), 120, "not committed: unseen elsewhere");
            d.end(false).await.unwrap();
            assert_eq!(d.count("main", "orders", "").await.unwrap(), 120, "rolled back");
            d.begin().await.unwrap();
            d.run("DELETE FROM orders WHERE customer_id = 1", 10, 0).await.unwrap();
            d.end(true).await.unwrap();
            assert_eq!(other.count("main", "orders", "").await.unwrap(), 80, "committed: seen by the other session");
            let long = "SELECT count(*) FROM range(10000000000) a, range(1000) b";
            let Canceller::Own(stop) = d.canceller() else { panic!("own canceller") };
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false)); let d2 = done.clone();
            let t0 = std::time::Instant::now();
            let stopper = std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_millis(300)); while !d2.load(std::sync::atomic::Ordering::SeqCst) { stop(); std::thread::sleep(std::time::Duration::from_millis(100)); } });
            let e = d.run(long, 10, 0).await.unwrap_err();
            done.store(true, std::sync::atomic::Ordering::SeqCst); stopper.join().unwrap();
            assert!(e.starts_with("Stopped"), "{e}"); assert!(t0.elapsed().as_secs() < 20);
            let t0 = std::time::Instant::now();
            assert!(d.run(long, 10, 1).await.unwrap_err().starts_with("Stopped")); assert!(t0.elapsed().as_secs() < 20);
            assert_eq!(d.run("SELECT 1", 10, 0).await.unwrap().rows[0][0].as_deref(), Some("1"), "usable after a stop");
            // files: missing folder, a new name, a file that is not a database, :memory:
            assert_eq!(Duck::connect(&cfg("x", "/nonexistent-folder-tern/x.duckdb")).await.err().unwrap(), "No such file: /nonexistent-folder-tern/x.duckdb");
            std::fs::write(t.0.join("junk.duckdb"), "this is not a database, just text. ".repeat(200)).unwrap();
            let e = Duck::connect(&cfg("j", &t.0.join("junk.duckdb").to_string_lossy())).await.err().unwrap();
            assert!(e.starts_with("This file is not a DuckDB database"), "{e}");
            let mut m = Duck::connect(&cfg("mem", ":memory:")).await.unwrap();
            m.exec("CREATE TABLE t AS SELECT 1 AS a").await.unwrap();
            let mut m2 = Duck::connect(&cfg("mem", ":memory:")).await.unwrap();
            assert_eq!(m2.count("main", "t", "").await.unwrap(), 1, "a connection's sessions share its :memory:");
        });
    }
}
