//! Talking to a database: MariaDB / MySQL now (PostgreSQL and Oracle later, behind the same calls).
//! Everything comes back as text (NULL apart), so any column type shows and any value can be sent to Claude.
use mysql_async::{prelude::*, Conn, Opts, OptsBuilder, Row, Value};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Col { pub name: String, pub ty: String }

/// A result: columns, rows (None = NULL), rows changed, whether more rows exist past the page, time taken.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Rows { pub cols: Vec<Col>, pub rows: Vec<Vec<Option<String>>>, pub affected: u64, pub more: bool, pub ms: u64, pub last_id: Option<u64> }

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct TableInfo { pub name: String, pub kind: String, pub rows: Option<u64>, pub comment: String }
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Column { pub name: String, pub ty: String, pub nullable: bool, pub key: String, pub default: Option<String>, pub extra: String, pub comment: String }
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct ForeignKey { pub name: String, pub columns: Vec<String>, pub table: String, pub ref_columns: Vec<String> }
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Index { pub name: String, pub columns: Vec<String>, pub unique: bool }
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Describe { pub columns: Vec<Column>, pub indexes: Vec<Index>, pub fks: Vec<ForeignKey>, pub ddl: String }

pub fn text(v: &Value) -> Option<String> {
    Some(match v {
        Value::NULL => return None,
        Value::Bytes(b) => String::from_utf8(b.clone()).unwrap_or_else(|_| format!("0x{}", b.iter().take(64).map(|x| format!("{x:02x}")).collect::<String>())),
        Value::Int(i) => i.to_string(), Value::UInt(u) => u.to_string(), Value::Float(f) => f.to_string(), Value::Double(d) => d.to_string(),
        Value::Date(y, m, d, h, mi, s, us) => if *h == 0 && *mi == 0 && *s == 0 && *us == 0 { format!("{y:04}-{m:02}-{d:02}") } else { format!("{y:04}-{m:02}-{d:02} {h:02}:{mi:02}:{s:02}{}", if *us > 0 { format!(".{us:06}") } else { String::new() }) },
        Value::Time(neg, d, h, m, s, us) => format!("{}{:02}:{m:02}:{s:02}{}", if *neg { "-" } else { "" }, d * 24 + *h as u32, if *us > 0 { format!(".{us:06}") } else { String::new() }),
    })
}
/// A cell of a row as text (None: NULL or no such column): rows are read untyped, so no server's answer can panic.
fn cell(r: &Row, i: usize) -> Option<String> { r.as_ref(i).and_then(text) }
fn s(r: &Row, i: usize) -> String { cell(r, i).unwrap_or_default() }
/// `name` quoted for MariaDB/MySQL.
pub fn q(name: &str) -> String { format!("`{}`", name.replace('`', "``")) }

/// MariaDB / MySQL.
pub struct My { pub conn: Conn, pub id: u32, /** MariaDB (else MySQL): how a read is given a time limit */ pub maria: bool }

impl My {
    pub async fn connect(host: &str, port: u16, user: &str, pass: &str, db: &str) -> Result<My, String> {
        let o = OptsBuilder::default().ip_or_hostname(host).tcp_port(port).user(Some(user)).pass(Some(pass)).db_name((!db.is_empty()).then_some(db))
            .conn_ttl(None).prefer_socket(false);
        let mut conn = Conn::new(Opts::from(o)).await.map_err(|e| friendly(&e.to_string()))?;
        let id = conn.id();
        let v: Option<String> = conn.query_first("SELECT VERSION()").await.unwrap_or(None);
        Ok(My { conn, id, maria: v.unwrap_or_default().to_lowercase().contains("mariadb") })
    }
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        let r: Vec<Row> = self.conn.query("SELECT SCHEMA_NAME FROM information_schema.SCHEMATA WHERE SCHEMA_NAME NOT IN ('information_schema','performance_schema','mysql','sys') ORDER BY 1").await.map_err(|e| friendly(&e.to_string()))?;
        Ok(r.iter().map(|r| s(r, 0)).collect())
    }
    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> {
        let r: Vec<Row> = self.conn.exec("SELECT TABLE_NAME, TABLE_TYPE, TABLE_ROWS, TABLE_COMMENT FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? ORDER BY TABLE_NAME", (db,)).await.map_err(|e| friendly(&e.to_string()))?;
        Ok(r.iter().map(|r| TableInfo { name: s(r, 0), kind: if s(r, 1).contains("VIEW") { "view".into() } else { "table".into() }, rows: cell(r, 2).and_then(|n| n.parse().ok()), comment: s(r, 3) }).collect())
    }
    /// (0.14.0) The database's own functions and procedures (for completion).
    pub async fn routines(&mut self, db: &str) -> Result<Vec<(String, String)>, String> {
        let r: Vec<Row> = self.conn.exec("SELECT ROUTINE_NAME, ROUTINE_TYPE FROM information_schema.ROUTINES WHERE ROUTINE_SCHEMA = ? ORDER BY 1 LIMIT 5000", (db,)).await.map_err(|e| friendly(&e.to_string()))?;
        Ok(r.iter().map(|r| (s(r, 0), s(r, 1))).collect())
    }
    pub async fn describe(&mut self, db: &str, table: &str) -> Result<Describe, String> {
        let cols: Vec<Row> = self.conn.exec("SELECT COLUMN_NAME, COLUMN_TYPE, IS_NULLABLE, COLUMN_KEY, COLUMN_DEFAULT, EXTRA, COLUMN_COMMENT FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION", (db, table)).await.map_err(|e| e.to_string())?;
        let idx: Vec<Row> = self.conn.exec("SELECT INDEX_NAME, COLUMN_NAME, NON_UNIQUE FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY INDEX_NAME, SEQ_IN_INDEX", (db, table)).await.map_err(|e| e.to_string())?;
        let fk: Vec<Row> = self.conn.exec("SELECT CONSTRAINT_NAME, COLUMN_NAME, REFERENCED_TABLE_NAME, REFERENCED_COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND REFERENCED_TABLE_NAME IS NOT NULL ORDER BY CONSTRAINT_NAME, ORDINAL_POSITION", (db, table)).await.map_err(|e| e.to_string())?;
        // a view answers with 4 columns (View, Create View, …): the definition is the second either way
        let ddl: Option<Row> = self.conn.query_first(format!("SHOW CREATE TABLE {}.{}", q(db), q(table))).await.unwrap_or(None);
        let cols: Vec<(String, String, String, String, Option<String>, String, String)> = cols.iter().map(|r| (s(r, 0), s(r, 1), s(r, 2), s(r, 3), cell(r, 4), s(r, 5), s(r, 6))).collect();
        let idx: Vec<(String, String, i64)> = idx.iter().map(|r| (s(r, 0), s(r, 1), s(r, 2).parse().unwrap_or(1))).collect();
        let fk: Vec<(String, String, String, String)> = fk.iter().map(|r| (s(r, 0), s(r, 1), s(r, 2), s(r, 3))).collect();
        let mut indexes: Vec<Index> = vec![];
        for (n, c, nu) in idx { match indexes.iter_mut().find(|i| i.name == n) { Some(i) => i.columns.push(c), None => indexes.push(Index { name: n, columns: vec![c], unique: nu == 0 }) } }
        let mut fks: Vec<ForeignKey> = vec![];
        for (n, c, t, rc) in fk { match fks.iter_mut().find(|f| f.name == n) { Some(f) => { f.columns.push(c); f.ref_columns.push(rc); } None => fks.push(ForeignKey { name: n, columns: vec![c], table: t, ref_columns: vec![rc] }) } }
        Ok(Describe { columns: cols.into_iter().map(|(name, ty, nl, key, default, extra, comment)| Column { name, ty, nullable: nl == "YES", key, default, extra, comment }).collect(), indexes, fks, ddl: ddl.map(|d| s(&d, 1)).unwrap_or_default() })
    }
    /// Run one statement; at most `limit` rows are kept (`more` says if there were more). `timeout_s`: the server
    /// stops a read that runs longer (MariaDB max_statement_time).
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let t0 = std::time::Instant::now();
        let st = super::safety::classify(sql);
        // a plain SELECT without LIMIT fetches only what is shown (one more row says "there is more"), not the whole table
        let base = sql.trim().trim_end_matches(';').trim();
        let capped = if st.kind == super::safety::Kind::Read && st.verb == "SELECT" && !base.to_uppercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == "LIMIT") { format!("{base} LIMIT {}", limit + 1) } else { base.to_string() };
        // a time limit: MariaDB's SET STATEMENT; MySQL's optimizer hint (milliseconds) right after SELECT
        let sql2 = if timeout_s > 0 && st.kind == super::safety::Kind::Read && st.verb == "SELECT" {
            if self.maria { format!("SET STATEMENT max_statement_time={timeout_s} FOR {capped}") }
            else { let i = capped.to_uppercase().find("SELECT").unwrap_or(0) + 6; format!("{} /*+ MAX_EXECUTION_TIME({}) */{}", &capped[..i], timeout_s as u64 * 1000, &capped[i..]) }
        } else { capped };
        let mut res = self.conn.query_iter(sql2).await.map_err(|e| friendly(&e.to_string()))?;
        let cols: Vec<Col> = res.columns_ref().iter().map(|c| Col { name: c.name_str().to_string(), ty: format!("{:?}", c.column_type()).trim_start_matches("MYSQL_TYPE_").to_lowercase() }).collect();
        let mut rows = vec![]; let mut more = false;
        while let Some(row) = res.next().await.map_err(|e| friendly(&e.to_string()))? {
            if rows.len() >= limit { more = true; continue }
            rows.push(row.unwrap().iter().map(text).collect());
        }
        let affected = res.affected_rows(); let last_id = res.last_insert_id();
        drop(res);
        Ok(Rows { cols, rows, affected, more, ms: t0.elapsed().as_millis() as u64, last_id })
    }
    /// Claude's reads: the database itself refuses any change (a read-only transaction), one statement, rows capped.
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        super::safety::read_only_ok(sql)?;
        self.conn.query_drop("START TRANSACTION READ ONLY").await.map_err(|e| e.to_string())?;
        let r = self.run(sql, limit, timeout_s).await;
        let _ = self.conn.query_drop("ROLLBACK").await;
        r
    }
    /// A page of a table, sorted and filtered (`filter` is a WHERE expression you typed, or empty).
    pub async fn page(&mut self, db: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        let mut sql = format!("SELECT * FROM {}.{}", q(db), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        if let Some((c, desc)) = order { sql.push_str(&format!(" ORDER BY {} {}", q(c), if desc { "DESC" } else { "ASC" })); }
        sql.push_str(&format!(" LIMIT {} OFFSET {offset}", limit + 1));
        let mut r = self.run(&sql, limit, 30).await?;
        if r.rows.len() > limit { r.rows.truncate(limit); r.more = true; }
        Ok(r)
    }
    pub async fn count(&mut self, db: &str, table: &str, filter: &str) -> Result<u64, String> {
        let mut sql = format!("SELECT COUNT(*) FROM {}.{}", q(db), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        Ok(self.conn.query_first::<Row, _>(sql).await.map_err(|e| friendly(&e.to_string()))?.and_then(|r| cell(&r, 0)).and_then(|n| n.parse().ok()).unwrap_or(0))
    }
    /// How many rows a write would touch (counted before it runs, for the approval card).
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> {
        let (table, cond) = touched_parts(sql)?;
        self.conn.query_first::<Row, _>(format!("SELECT COUNT(*) FROM {table} WHERE {cond}")).await.ok().flatten().and_then(|r| cell(&r, 0)).and_then(|n| n.parse().ok())
    }
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> { self.conn.query_drop(sql).await.map_err(|e| friendly(&e.to_string())) }
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> {
        let r: Option<String> = self.conn.query_first::<Row, _>(format!("EXPLAIN FORMAT=JSON {sql}")).await.map_err(|e| friendly(&e.to_string()))?.and_then(|r| cell(&r, 0));
        Ok(r.unwrap_or_default())
    }
}
/// Stop this connection's running query (from another connection: KILL QUERY).
pub async fn cancel(host: &str, port: u16, user: &str, pass: &str, conn_id: u32) -> Result<(), String> {
    let mut d = My::connect(host, port, user, pass, "").await?;
    d.exec(&format!("KILL QUERY {conn_id}")).await
}
/// The table and condition of an UPDATE / DELETE (to count the rows it would touch).
pub fn touched_parts(sql: &str) -> Option<(String, String)> {
    let st = super::safety::classify(sql);
    let w: Vec<String> = sql.split_whitespace().map(str::to_string).collect();
    let up = |s: &str| s.to_uppercase();
    let where_at = w.iter().position(|x| up(x) == "WHERE");
    let table = match st.verb.as_str() { "UPDATE" => w.get(1).cloned(), "DELETE" => w.iter().position(|x| up(x) == "FROM").and_then(|i| w.get(i + 1).cloned()), _ => None }?;
    let cond = where_at.map(|i| w[i + 1..].join(" ")).unwrap_or_else(|| "1=1".into());
    let cond = cond.split(|c| c == ';').next().unwrap_or("").to_string();
    Some((table, regex_cut(&cond)))
}
/// ORDER BY / LIMIT after the WHERE of an UPDATE/DELETE are not part of the condition.
fn regex_cut(cond: &str) -> String {
    let u = cond.to_uppercase();
    let cut = [" ORDER BY ", " LIMIT "].iter().filter_map(|k| u.find(k)).min().unwrap_or(cond.len());
    cond[..cut].to_string()
}
/// Database errors in plain words, with the server's own text kept.
pub fn friendly(e: &str) -> String {
    let l = e.to_lowercase();
    if l.contains("access denied") { return format!("The database refused the user or password. ({e})") }
    if l.contains("connection refused") || l.contains("os error 61") { return "Nothing answered at that host and port (is the database running? is the port right?)".into() }
    if l.contains("unknown database") { return format!("That database does not exist on the server. ({e})") }
    if l.contains("max_statement_time") || l.contains("query execution was interrupted") || l.contains("execution time limit") || l.contains("query was interrupted") { return "Stopped: it ran longer than the time limit (or you cancelled it).".into() }
    e.trim_start_matches("Server error: ").to_string()
}

/// An open database session of any kind; each does the same things in its own words.
pub enum Db { My(My), Pg(super::pg::Pg), Ora(super::ora::Ora) }
/// How a running statement is stopped from outside its session.
#[derive(Clone)]
pub enum Canceller { My { conn_id: u32 }, Pg(tokio_postgres::CancelToken), Ora(std::sync::Arc<oracle::Connection>) }
macro_rules! each { ($s:expr, $d:ident => $e:expr) => { match $s { Db::My($d) => $e, Db::Pg($d) => $e, Db::Ora($d) => $e } } }
impl Db {
    pub async fn connect(cfg: &super::config::DbConn, host: &str, port: u16, pass: &str) -> Result<Db, String> {
        use super::config::Engine;
        Ok(match cfg.engine {
            Engine::Postgres => Db::Pg(super::pg::Pg::connect(host, port, &cfg.user, pass, &cfg.database, cfg.schema.as_deref()).await?),
            Engine::Oracle => Db::Ora(super::ora::Ora::connect(host, port, &cfg.user, pass, &cfg.database, cfg.schema.as_deref(), cfg.auto_commit()).await?),
            _ => Db::My(My::connect(host, port, &cfg.user, pass, if cfg.schema.as_deref().is_some_and(|s| !s.is_empty()) { cfg.schema.as_deref().unwrap() } else { &cfg.database }).await?),
        })
    }
    pub fn canceller(&self) -> Canceller { match self { Db::My(d) => Canceller::My { conn_id: d.id }, Db::Pg(d) => Canceller::Pg(d.cancel.clone()), Db::Ora(d) => Canceller::Ora(d.conn.clone()) } }
    /// Schema changes are committed at once (MariaDB, MySQL, Oracle) or wait in the transaction (PostgreSQL).
    pub fn ddl_commits(&self) -> bool { !matches!(self, Db::Pg(_)) }
    pub async fn databases(&mut self) -> Result<Vec<String>, String> { each!(self, d => d.databases().await) }
    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> { each!(self, d => d.tables(db).await) }
    pub async fn describe(&mut self, db: &str, table: &str) -> Result<Describe, String> { each!(self, d => d.describe(db, table).await) }
    pub async fn routines(&mut self, db: &str) -> Result<Vec<(String, String)>, String> { each!(self, d => d.routines(db).await) }
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> { each!(self, d => d.run(sql, limit, timeout_s).await) }
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> { each!(self, d => d.read(sql, limit, timeout_s).await) }
    pub async fn page(&mut self, db: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> { each!(self, d => d.page(db, table, filter, order, offset, limit).await) }
    pub async fn count(&mut self, db: &str, table: &str, filter: &str) -> Result<u64, String> { each!(self, d => d.count(db, table, filter).await) }
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> { each!(self, d => d.rows_touched(sql).await) }
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> { each!(self, d => d.exec(sql).await) }
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> { each!(self, d => d.explain(sql).await) }
    /// Start a transaction for changes that wait for Commit.
    pub async fn begin(&mut self) -> Result<(), String> { match self { Db::My(d) => d.exec("START TRANSACTION").await, Db::Pg(d) => d.exec("BEGIN").await, Db::Ora(d) => d.begin().await } }
}
/// Quote a name the way this database does.
pub fn quote(engine: super::config::Engine, name: &str) -> String { if matches!(engine, super::config::Engine::Mariadb | super::config::Engine::Mysql) { q(name) } else { super::pg::q(name) } }
/// Text as a literal for this database (MariaDB/MySQL also escape backslashes).
pub fn literal(engine: super::config::Engine, s: &str) -> String { if matches!(engine, super::config::Engine::Mariadb | super::config::Engine::Mysql) { format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''")) } else { super::pg::lit(s) } }
