//! (0.14.0) Microsoft SQL Server (and Azure SQL) through TDS (tiberius). The tree's first level is the schemas of the
//! connection's database ("dbo" first). Values come back as text. Encryption like psql's sslmode=prefer: the login is
//! always encrypted, everything when the server asks for it (Azure SQL does); the certificate is not checked (a local
//! server has a self-signed one). A running statement is stopped with TDS' attention signal, which leaves the
//! connection usable (when it cannot, Tern opens it again and says so).
use super::config::DbConn;
use super::driver::{Canceller, Col, Column, Describe, ForeignKey, Index, Rows, TableInfo};
use super::safety::Kind;
use futures::TryStreamExt;
use std::sync::Arc;
use tiberius::{AuthMethod, Client, ColumnData, ColumnType, Config, EncryptionLevel, QueryItem};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

type Conn = Client<Compat<TcpStream>>;

/// SQL Server.
pub struct Ms { client: Conn, cfg: Config, stop: Arc<tokio::sync::Notify>, in_tx: bool }

/// [name] quoted for SQL Server.
pub fn q(name: &str) -> String { format!("[{}]", name.replace(']', "]]")) }
/// N'text' as a SQL Server literal.
pub fn lit(s: &str) -> String { format!("N'{}'", s.replace('\'', "''")) }

/// SQL Server's errors in plain words, with its own text kept.
pub fn friendly(m: &str) -> String {
    let l = m.to_lowercase();
    if l.contains("login failed") || l.contains("code: 18456") { return format!("The database refused the user or password. ({m})") }
    if l.contains("connection refused") || l.contains("os error 61") || l.contains("os error 111") { return "Nothing answered at that host and port (is the database running? is the port right?)".into() }
    if l.contains("cannot open database") { return format!("That database does not exist on the server, or this user may not open it. ({m})") }
    if l.contains("timed out") && l.contains("connect") { return "Nothing answered at that host and port in 15 s (is the database running? is the port right? a firewall?)".into() }
    if l.contains("operation cancelled") || l.contains("operation canceled") { return "Stopped: it ran longer than the time limit (or you cancelled it).".into() }
    m.to_string()
}
fn err(e: tiberius::error::Error) -> String {
    match &e { tiberius::error::Error::Server(t) => friendly(&format!("{} (code {})", t.message(), t.code())), _ => friendly(&e.to_string()) }
}
const STOPPED: &str = "Stopped: it ran longer than the time limit (or you cancelled it).";

/// Days since 0001-01-01 as (year, month, day) (the proleptic Gregorian calendar, as SQL Server's `date`).
fn ymd(days: i64) -> (i64, u32, u32) {
    // Howard Hinnant's civil_from_days, shifted from 1970-01-01 to 0001-01-01
    let z = days - 719_162 + 719_468;
    let era = z.div_euclid(146_097); let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32; let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + if m <= 2 { 1 } else { 0 }, m, d)
}
fn date_text(days: i64) -> String { let (y, m, d) = ymd(days); format!("{y:04}-{m:02}-{d:02}") }
/// A time of day from units of 10^-scale seconds: HH:MM:SS, with the fraction when there is one.
fn time_text(inc: u64, scale: u8) -> String {
    let per = 10u64.pow(scale as u32); let (secs, frac) = (inc / per, inc % per);
    let f = if frac > 0 { format!(".{:0w$}", frac, w = scale as usize).trim_end_matches('0').to_string() } else { String::new() };
    format!("{:02}:{:02}:{:02}{f}", secs / 3600, secs / 60 % 60, secs % 60)
}
/// 1900-01-01 counted from 0001-01-01 (`datetime` and `smalldatetime` count from 1900).
const DAYS_1900: i64 = 693_595;
/// A decimal exactly as stored (value × 10^-scale).
fn decimal_text(value: i128, scale: u8) -> String {
    let digits = value.unsigned_abs().to_string();
    let s = scale as usize;
    let body = if s == 0 { digits } else { let p = format!("{digits:0>w$}", w = s + 1); format!("{}.{}", &p[..p.len() - s], &p[p.len() - s..]) };
    if value < 0 { format!("-{body}") } else { body }
}

/// A value as text (None: NULL). Dates ISO 8601, a datetimeoffset with its offset, decimals exact, bit as true/false,
/// binary as 0x hex of its first 64 bytes.
pub fn text(v: &ColumnData<'_>) -> Option<String> {
    Some(match v {
        ColumnData::U8(x) => x.as_ref()?.to_string(),
        ColumnData::I16(x) => x.as_ref()?.to_string(),
        ColumnData::I32(x) => x.as_ref()?.to_string(),
        ColumnData::I64(x) => x.as_ref()?.to_string(),
        ColumnData::F32(x) => x.as_ref()?.to_string(),
        ColumnData::F64(x) => x.as_ref()?.to_string(),
        ColumnData::Bit(x) => if (*x)? { "true".into() } else { "false".into() },
        ColumnData::String(x) => x.as_ref()?.to_string(),
        ColumnData::Guid(x) => x.as_ref()?.to_string().to_uppercase(),
        ColumnData::Binary(x) => format!("0x{}", x.as_ref()?.iter().take(64).map(|b| format!("{b:02x}")).collect::<String>()),
        ColumnData::Numeric(x) => { let n = (*x)?; decimal_text(n.value(), n.scale()) }
        ColumnData::Xml(x) => x.as_ref()?.as_ref().clone().into_string(),
        ColumnData::DateTime(x) => {
            let d = (*x)?;
            // 1/300 s since midnight, shown in milliseconds as SQL Server does
            let ms = (d.seconds_fragments() as u64 * 1000 + 150) / 300;
            let t = time_text(ms, 3);
            format!("{} {t}", date_text(DAYS_1900 + d.days() as i64))
        }
        ColumnData::SmallDateTime(x) => { let d = (*x)?; format!("{} {}", date_text(DAYS_1900 + d.days() as i64), time_text(d.seconds_fragments() as u64 * 60, 0)) }
        ColumnData::Time(x) => { let t = (*x)?; time_text(t.increments(), t.scale()) }
        ColumnData::Date(x) => date_text((*x)?.days() as i64),
        ColumnData::DateTime2(x) => { let d = (*x)?; format!("{} {}", date_text(d.date().days() as i64), time_text(d.time().increments(), d.time().scale())) }
        ColumnData::DateTimeOffset(x) => {
            // stored in UTC with the offset beside it: shown as the local time and its offset
            let o = (*x)?; let (dt, off) = (o.datetime2(), o.offset() as i64);
            let scale = dt.time().scale(); let per_day = 86_400i128 * 10i128.pow(scale as u32);
            let total = dt.date().days() as i128 * per_day + dt.time().increments() as i128 + off as i128 * 60 * 10i128.pow(scale as u32);
            let (days, inc) = (total.div_euclid(per_day), total.rem_euclid(per_day));
            format!("{} {}{}{:02}:{:02}", date_text(days as i64), time_text(inc as u64, scale), if off < 0 { '-' } else { '+' }, off.abs() / 60, off.abs() % 60)
        }
    })
}
/// The readable name of a result column's type (the result has no lengths: the table's columns have them).
fn type_name(t: ColumnType) -> &'static str {
    use ColumnType::*;
    match t {
        Null => "", Bit | Bitn => "bit", Int1 => "tinyint", Int2 => "smallint", Int4 | Intn => "int", Int8 => "bigint", Float4 => "real", Float8 | Floatn => "float",
        Money => "money", Money4 => "smallmoney", Datetime4 => "smalldatetime", Datetime | Datetimen => "datetime", Guid => "uniqueidentifier",
        Decimaln => "decimal", Numericn => "numeric", Daten => "date", Timen => "time", Datetime2 => "datetime2", DatetimeOffsetn => "datetimeoffset",
        BigVarBin => "varbinary", BigVarChar => "varchar", BigBinary => "binary", BigChar => "char", NVarchar => "nvarchar", NChar => "nchar",
        Xml => "xml", Udt => "udt", Text => "text", Image => "image", NText => "ntext", SSVariant => "sql_variant",
    }
}
/// A table column's type as written in CREATE TABLE: varchar(20), nvarchar(max), decimal(10,2), datetime2(3)…
pub fn column_type(name: &str, max_length: i64, precision: i64, scale: i64) -> String {
    match name {
        "varchar" | "char" | "varbinary" | "binary" => if max_length < 0 { format!("{name}(max)") } else { format!("{name}({max_length})") },
        "nvarchar" | "nchar" => if max_length < 0 { format!("{name}(max)") } else { format!("{name}({})", max_length / 2) },
        "decimal" | "numeric" => format!("{name}({precision},{scale})"),
        "datetime2" | "time" | "datetimeoffset" if scale != 7 => format!("{name}({scale})"),
        _ => name.to_string(),
    }
}

/// The batches of a script: SQL Server tools end a batch with a line `GO`, which the server itself does not know.
pub fn batches(sql: &str) -> Vec<String> {
    let mut out = vec![]; let mut cur = String::new();
    for line in sql.lines() {
        if line.trim().eq_ignore_ascii_case("go") { if !cur.trim().is_empty() { out.push(std::mem::take(&mut cur)); } cur.clear(); continue }
        cur.push_str(line); cur.push('\n');
    }
    if !cur.trim().is_empty() { out.push(cur); }
    out.into_iter().map(|b| b.trim().to_string()).collect()
}
fn words_upper(s: &str) -> Vec<String> { s.to_uppercase().split(|c: char| !(c.is_alphanumeric() || c == '_')).filter(|w| !w.is_empty()).map(str::to_string).collect() }
/// A plain SELECT that would fetch a whole table (no TOP, OFFSET / FETCH, or INTO): capped with SET ROWCOUNT.
pub fn needs_cap(batch: &str) -> bool {
    let s = super::safety::split_for(super::config::Engine::Mssql, batch);
    let [one] = s.as_slice() else { return false };
    one.kind == Kind::Read && one.verb == "SELECT" && !words_upper(&one.text).iter().any(|w| matches!(w.as_str(), "TOP" | "OFFSET" | "FETCH" | "INTO"))
}
/// Only data changes that answer nothing (no OUTPUT): run through sp_executesql, which counts the rows changed.
pub fn only_changes(batch: &str) -> bool {
    let s = super::safety::split_for(super::config::Engine::Mssql, batch);
    !s.is_empty() && s.iter().all(|x| x.kind == Kind::Write && matches!(x.verb.as_str(), "INSERT" | "UPDATE" | "DELETE" | "MERGE") && !words_upper(&x.text).iter().any(|w| w == "OUTPUT"))
}
/// The SQL of a page of a table: OFFSET / FETCH needs an ORDER BY (none chosen: the table's own order).
pub fn page_sql(schema: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> String {
    let mut sql = format!("SELECT * FROM {}.{}", q(schema), q(table));
    if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
    match order { Some((c, desc)) => sql.push_str(&format!(" ORDER BY {} {}", q(c), if desc { "DESC" } else { "ASC" })), None => sql.push_str(" ORDER BY (SELECT NULL)") }
    sql.push_str(&format!(" OFFSET {offset} ROWS FETCH NEXT {} ROWS ONLY", limit + 1));
    sql
}

/// What a batch answered.
#[derive(Default)]
struct Out { cols: Vec<Col>, rows: Vec<Vec<Option<String>>>, more: bool, affected: u64 }

/// Open a session: TCP, the login, and Azure SQL's redirect to the server that holds the database.
async fn open(cfg: Config) -> Result<(Conn, Config), String> {
    let mut cfg = cfg;
    for _ in 0..3 {
        let addr = cfg.get_addr();
        let tcp = tokio::time::timeout(std::time::Duration::from_secs(15), TcpStream::connect(&addr)).await
            .map_err(|_| "Nothing answered at that host and port in 15 s (is the database running? is the port right? a firewall?)".to_string())?
            .map_err(|e| friendly(&e.to_string()))?;
        let _ = tcp.set_nodelay(true);
        match tokio::time::timeout(std::time::Duration::from_secs(20), Client::connect(cfg.clone(), tcp.compat_write())).await {
            Err(_) => return Err("The server did not finish the login in 20 s".into()),
            Ok(Ok(c)) => return Ok((c, cfg)),
            Ok(Err(tiberius::error::Error::Routing { host, port })) => { cfg.host(&host); cfg.port(port); }
            Ok(Err(e)) => return Err(err(e)),
        }
    }
    Err("The server kept sending Tern to another server (Azure SQL redirect): stopped after 3".into())
}
/// The login: SQL authentication, the database (empty: the login's default, master for most; Azure SQL's contained
/// users need theirs named), Tern's name.
pub fn config(cfg: &DbConn, host: &str, port: u16, pass: &str) -> Config {
    let mut c = Config::new();
    c.host(host); c.port(port);
    c.authentication(AuthMethod::sql_server(&cfg.user, pass));
    if !cfg.database.trim().is_empty() { c.database(cfg.database.trim()); }
    c.application_name("Tern");
    c.encryption(EncryptionLevel::Off);
    c.trust_cert();
    // Tern gives reads its own time limits and Stop: no per-response limit inside the driver
    c.command_timeout(None);
    c.lossy_utf16_decoding(true);
    c
}

impl Ms {
    pub async fn connect(cfg: &DbConn, host: &str, port: u16, pass: &str) -> Result<Ms, String> {
        super::web::tls_default();
        let (client, cfg) = open(config(cfg, host, port, pass)).await?;
        Ok(Ms { client, cfg, stop: Arc::new(tokio::sync::Notify::new()), in_tx: false })
    }
    /// One batch: its results read as text (the last that has columns kept, `limit` rows of it), or, for data changes
    /// only, the rows changed. `cap`: the reader stops after `limit` + 1 rows (SET ROWCOUNT did the rest).
    async fn batch(c: &mut Conn, sql: &str, limit: usize) -> Result<Out, tiberius::error::Error> {
        if only_changes(sql) { return Ok(Out { affected: c.execute(sql, &[]).await?.total(), ..Default::default() }) }
        let mut s = c.simple_query(sql).await?;
        let mut out = Out::default();
        let mut cur: Option<(Vec<Col>, Vec<Vec<Option<String>>>, bool)> = None;
        while let Some(item) = s.try_next().await? {
            match item {
                QueryItem::Metadata(m) => {
                    if let Some((cols, rows, more)) = cur.take() { if !cols.is_empty() { out.cols = cols; out.rows = rows; out.more = more; } }
                    cur = Some((m.columns().iter().map(|c| Col { name: c.name().to_string(), ty: type_name(c.column_type()).to_string() }).collect(), vec![], false));
                }
                QueryItem::Row(r) => {
                    let Some((_, rows, more)) = cur.as_mut() else { continue };
                    if rows.len() >= limit { *more = true; continue }
                    rows.push(r.cells().map(|(_, v)| text(v)).collect());
                }
            }
        }
        if let Some((cols, rows, more)) = cur.take() { if !cols.is_empty() { out.cols = cols; out.rows = rows; out.more = more; } }
        Ok(out)
    }
    /// Run `f` on the session, stopped by the time limit (`timeout_s` > 0) or by Stop: the server is told with an
    /// attention, and when that fails the session is opened again (said in the error).
    async fn guarded(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Out, String> {
        let cap = needs_cap(sql);
        let text = if cap { format!("SET ROWCOUNT {}; {sql}", limit + 1) } else { sql.to_string() };
        let stop = self.stop.clone();
        let stopped = stop.notified();
        let limit_t = async { if timeout_s > 0 { tokio::time::sleep(std::time::Duration::from_secs(timeout_s as u64)).await } else { std::future::pending::<()>().await } };
        let r = tokio::select! {
            r = Self::batch(&mut self.client, &text, limit) => Some(r),
            _ = stopped => None,
            _ = limit_t => None,
        };
        let r = match r {
            Some(r) => r.map_err(err),
            None => {
                let ok = matches!(tokio::time::timeout(std::time::Duration::from_secs(10), self.client.cancel_query()).await, Ok(Ok(())));
                if ok { Err(STOPPED.to_string()) } else {
                    let was = self.in_tx;
                    let (c, cfg) = open(self.cfg.clone()).await.map_err(|e| format!("{STOPPED} The connection could not be used after it and did not open again: {e}"))?;
                    self.client = c; self.cfg = cfg; self.in_tx = false;
                    Err(format!("{STOPPED} The connection was opened again{}.", if was { ": the changes waiting for Commit were rolled back" } else { "" }))
                }
            }
        };
        // the cap is for this statement only, whatever happened to it
        if cap { if let Ok(s) = self.client.simple_query("SET ROWCOUNT 0").await { let _ = s.into_results().await; } }
        r
    }
    async fn rows_of(&mut self, sql: &str) -> Result<Vec<Vec<Option<String>>>, String> {
        let s = self.client.simple_query(sql).await.map_err(err)?;
        Ok(s.into_first_result().await.map_err(err)?.iter().map(|r| r.cells().map(|(_, v)| text(v)).collect()).collect())
    }
    /// The schemas of this database that hold tables or views ("dbo" first): the level under a connection in the tree.
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        Ok(self.rows_of("SELECT s.name FROM sys.schemas s WHERE (s.name = N'dbo' OR EXISTS (SELECT 1 FROM sys.objects o WHERE o.schema_id = s.schema_id AND o.type IN ('U','V'))) AND s.name NOT IN (N'sys', N'INFORMATION_SCHEMA', N'guest') AND s.name NOT LIKE N'db[_]%' ORDER BY CASE WHEN s.name = N'dbo' THEN 0 ELSE 1 END, s.name").await?
            .into_iter().filter_map(|r| r.into_iter().next().flatten()).collect())
    }
    /// Tables and views, with rows as SQL Server counts them (sys.partitions: cheap, nearly exact) and their description.
    pub async fn tables(&mut self, schema: &str) -> Result<Vec<TableInfo>, String> {
        let r = self.rows_of(&format!("SELECT o.name, RTRIM(o.type), (SELECT SUM(p.rows) FROM sys.partitions p WHERE p.object_id = o.object_id AND p.index_id IN (0,1)), CAST(ep.value AS nvarchar(4000)) FROM sys.objects o LEFT JOIN sys.extended_properties ep ON ep.major_id = o.object_id AND ep.minor_id = 0 AND ep.class = 1 AND ep.name = N'MS_Description' WHERE o.schema_id = SCHEMA_ID({}) AND o.type IN ('U','V') ORDER BY o.name", lit(schema))).await?;
        Ok(r.into_iter().map(|x| TableInfo { name: x[0].clone().unwrap_or_default(), kind: if x[1].as_deref() == Some("V") { "view".into() } else { "table".into() }, rows: x[2].as_deref().and_then(|n| n.parse().ok()), comment: x[3].clone().unwrap_or_default() }).collect())
    }
    /// The schema's procedures and functions (for completion).
    pub async fn routines(&mut self, schema: &str) -> Result<Vec<(String, String)>, String> {
        let r = self.rows_of(&format!("SELECT TOP 5000 o.name, CASE WHEN o.type IN ('P','PC') THEN 'PROCEDURE' ELSE 'FUNCTION' END FROM sys.objects o WHERE o.schema_id = SCHEMA_ID({}) AND o.type IN ('P','PC','FN','IF','TF','FS','FT') ORDER BY o.name", lit(schema))).await?;
        Ok(r.into_iter().map(|x| (x[0].clone().unwrap_or_default(), x[1].clone().unwrap_or_default())).collect())
    }
    pub async fn describe(&mut self, schema: &str, table: &str) -> Result<Describe, String> {
        let obj = format!("OBJECT_ID({})", lit(&format!("{}.{}", q(schema), q(table))));
        let cols = self.rows_of(&format!("SELECT c.name, t.name, CAST(c.max_length AS int), CAST(c.precision AS int), CAST(c.scale AS int), c.is_nullable, c.is_identity, dc.definition, CAST(ep.value AS nvarchar(4000)), cc.definition, CAST(idc.seed_value AS nvarchar(40)), CAST(idc.increment_value AS nvarchar(40)) FROM sys.columns c JOIN sys.types t ON t.user_type_id = c.user_type_id LEFT JOIN sys.default_constraints dc ON dc.object_id = c.default_object_id LEFT JOIN sys.computed_columns cc ON cc.object_id = c.object_id AND cc.column_id = c.column_id LEFT JOIN sys.identity_columns idc ON idc.object_id = c.object_id AND idc.column_id = c.column_id LEFT JOIN sys.extended_properties ep ON ep.major_id = c.object_id AND ep.minor_id = c.column_id AND ep.class = 1 AND ep.name = N'MS_Description' WHERE c.object_id = {obj} ORDER BY c.column_id")).await?;
        if cols.is_empty() { return Err(format!("No such table or view: {schema}.{table}")) }
        let idx = self.rows_of(&format!("SELECT i.name, c.name, i.is_unique, i.is_primary_key, i.is_unique_constraint, i.type_desc, ic.is_descending_key FROM sys.indexes i JOIN sys.index_columns ic ON ic.object_id = i.object_id AND ic.index_id = i.index_id JOIN sys.columns c ON c.object_id = ic.object_id AND c.column_id = ic.column_id WHERE i.object_id = {obj} AND i.name IS NOT NULL AND ic.is_included_column = 0 ORDER BY i.name, ic.key_ordinal")).await?;
        let fk = self.rows_of(&format!("SELECT fk.name, pc.name, rt.name, rc.name, SCHEMA_NAME(rt.schema_id) FROM sys.foreign_keys fk JOIN sys.foreign_key_columns fkc ON fkc.constraint_object_id = fk.object_id JOIN sys.columns pc ON pc.object_id = fkc.parent_object_id AND pc.column_id = fkc.parent_column_id JOIN sys.objects rt ON rt.object_id = fkc.referenced_object_id JOIN sys.columns rc ON rc.object_id = fkc.referenced_object_id AND rc.column_id = fkc.referenced_column_id WHERE fk.parent_object_id = {obj} ORDER BY fk.name, fkc.constraint_column_id")).await?;
        let view = self.rows_of(&format!("SELECT OBJECT_DEFINITION({obj}) WHERE OBJECTPROPERTY({obj}, 'IsView') = 1")).await?.into_iter().next().and_then(|r| r.into_iter().next().flatten());
        let checks = if view.is_none() { self.rows_of(&format!("SELECT name, definition FROM sys.check_constraints WHERE parent_object_id = {obj} ORDER BY name")).await.unwrap_or_default() } else { vec![] };
        Ok(describe_from(schema, table, &cols, &idx, &fk, &checks, view))
    }
    /// One text as typed in a console (batches split at `GO` lines): the rows of the last result that has columns, at
    /// most `limit`; rows changed for data changes. `timeout_s` > 0: stopped after that time.
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let t0 = std::time::Instant::now();
        let mut rows = Rows::default();
        for b in batches(sql) {
            let o = self.guarded(&b, limit, timeout_s).await?;
            self.track(&b);
            rows.affected += o.affected;
            if !o.cols.is_empty() { rows.cols = o.cols; rows.rows = o.rows; rows.more = o.more; }
        }
        rows.ms = t0.elapsed().as_millis() as u64;
        Ok(rows)
    }
    /// What the user's own transaction statements do (to know when a reconnect loses waiting changes).
    fn track(&mut self, sql: &str) {
        for st in super::safety::split(sql) {
            if st.kind != Kind::Tx { continue }
            let w = words_upper(&st.text);
            match (w.first().map(String::as_str), w.get(1).map(String::as_str)) {
                (Some("BEGIN"), _) => self.in_tx = true,
                (Some("COMMIT"), _) => self.in_tx = false,
                (Some("ROLLBACK"), Some("TRAN") | Some("TRANSACTION") | Some("WORK")) if w.len() > 2 => {}
                (Some("ROLLBACK"), _) => self.in_tx = false,
                _ => {}
            }
        }
    }
    /// Claude's reads: one plain read, inside a transaction (or a savepoint of the open one) that is always rolled back,
    /// since SQL Server has no read-only transaction (SELECT … INTO would create a table: the rollback takes it back).
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        super::safety::read_only_for(super::config::Engine::Mssql, sql)?;
        let open = self.trancount().await? > 0;
        self.raw(if open { "SAVE TRANSACTION tern_read" } else { "BEGIN TRANSACTION" }).await?;
        let t0 = std::time::Instant::now();
        let r = self.guarded(sql.trim().trim_end_matches(';'), limit, timeout_s.max(1)).await;
        // after a reconnect nothing is open any more
        if self.trancount().await.unwrap_or(0) > 0 { let _ = self.raw(if open { "ROLLBACK TRANSACTION tern_read" } else { "ROLLBACK TRANSACTION" }).await; }
        let o = r?;
        Ok(Rows { cols: o.cols, rows: o.rows, more: o.more, ms: t0.elapsed().as_millis() as u64, ..Default::default() })
    }
    async fn trancount(&mut self) -> Result<i64, String> {
        Ok(self.rows_of("SELECT @@TRANCOUNT").await?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok()).unwrap_or(0))
    }
    pub async fn page(&mut self, schema: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        self.run(&page_sql(schema, table, filter, order, offset, limit), limit, 30).await
    }
    pub async fn count(&mut self, schema: &str, table: &str, filter: &str) -> Result<u64, String> {
        let mut sql = format!("SELECT COUNT_BIG(*) FROM {}.{}", q(schema), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        Ok(self.rows_of(&sql).await?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok()).unwrap_or(0))
    }
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> {
        let (table, cond) = super::driver::touched_parts(sql)?;
        self.rows_of(&format!("SELECT COUNT_BIG(*) FROM {table} WHERE {cond}")).await.ok()?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok())
    }
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> { self.raw(sql).await?; self.track(sql); Ok(()) }
    /// A batch whose results are not needed (Tern's own statements: not counted as the user's transaction).
    async fn raw(&mut self, sql: &str) -> Result<(), String> {
        let s = self.client.simple_query(sql).await.map_err(err)?;
        s.into_results().await.map_err(err)?;
        Ok(())
    }
    /// The estimated plan as SQL Server's text tree (SHOWPLAN_TEXT: the statement is not run).
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> {
        self.raw("SET SHOWPLAN_TEXT ON").await?;
        let r = async { let s = self.client.simple_query(sql.trim().trim_end_matches(';')).await?; s.into_results().await }.await;
        let _ = self.raw("SET SHOWPLAN_TEXT OFF").await;
        let sets = r.map_err(err)?;
        // the first result repeats the statement; the plan's rows follow
        let lines: Vec<String> = sets.iter().skip(1).flat_map(|s| s.iter().filter_map(|r| r.cells().next().and_then(|(_, v)| text(v)))).collect();
        if lines.is_empty() { return Err("SQL Server gave no plan for this statement".into()) }
        Ok(lines.join("\n"))
    }
    /// A transaction for changes that wait for Commit. XACT_ABORT OFF: an error (or a stopped statement) keeps what
    /// waits instead of rolling it all back.
    pub async fn begin(&mut self) -> Result<(), String> { self.raw("SET XACT_ABORT OFF; BEGIN TRANSACTION").await?; self.in_tx = true; Ok(()) }
    /// Commit or roll back, only when a transaction is open.
    pub async fn end(&mut self, keep: bool) -> Result<(), String> {
        let r = self.raw(if keep { "IF @@TRANCOUNT > 0 COMMIT TRANSACTION" } else { "IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION" }).await;
        self.in_tx = false;
        r
    }
    /// Stop: wakes the running call, which sends the attention itself (the session is not shared across tasks).
    pub fn canceller(&self) -> Canceller { let s = self.stop.clone(); Canceller::Own(Arc::new(move || s.notify_waiters())) }
}

/// The description of a table from the catalog's rows (columns, index columns, foreign key columns, checks; a view's
/// definition), with its DDL put together (SQL Server has no SHOW CREATE TABLE).
fn describe_from(schema: &str, table: &str, cols: &[Vec<Option<String>>], idx: &[Vec<Option<String>>], fk: &[Vec<Option<String>>], checks: &[Vec<Option<String>>], view: Option<String>) -> Describe {
    let s = |r: &Vec<Option<String>>, i: usize| r.get(i).cloned().flatten().unwrap_or_default();
    let n = |r: &Vec<Option<String>>, i: usize| s(r, i).parse::<i64>().unwrap_or(0);
    let yes = |r: &Vec<Option<String>>, i: usize| s(r, i) == "true";
    let mut indexes: Vec<Index> = vec![];
    for r in idx { let name = s(r, 0); match indexes.iter_mut().find(|i| i.name == name) { Some(i) => i.columns.push(s(r, 1)), None => indexes.push(Index { name, columns: vec![s(r, 1)], unique: yes(r, 2) }) } }
    let pk: Vec<String> = idx.iter().filter(|r| yes(r, 3)).map(|r| s(r, 1)).collect();
    let mut fks: Vec<ForeignKey> = vec![];
    for r in fk { let name = s(r, 0); match fks.iter_mut().find(|f| f.name == name) { Some(f) => { f.columns.push(s(r, 1)); f.ref_columns.push(s(r, 3)); } None => fks.push(ForeignKey { name, columns: vec![s(r, 1)], table: s(r, 2), ref_columns: vec![s(r, 3)] }) } }
    let columns: Vec<Column> = cols.iter().map(|r| {
        let name = s(r, 0);
        let uni = !pk.contains(&name) && idx.iter().any(|i| yes(i, 2) && s(i, 1) == name && idx.iter().filter(|j| s(j, 0) == s(i, 0)).count() == 1);
        Column { ty: column_type(&s(r, 1), n(r, 2), n(r, 3), n(r, 4)), nullable: yes(r, 5), key: if pk.contains(&name) { "PRI".into() } else if uni { "UNI".into() } else { String::new() },
            default: r.get(7).cloned().flatten(), extra: if yes(r, 6) { "identity".into() } else if r.get(9).cloned().flatten().is_some() { "computed".into() } else { String::new() }, comment: s(r, 8), name }
    }).collect();
    let full = format!("{}.{}", q(schema), q(table));
    let ddl = match view {
        Some(v) => v.trim().to_string(),
        None => {
            let mut parts: Vec<String> = cols.iter().map(|r| match r.get(9).cloned().flatten() {
                Some(expr) => format!("  {} AS {expr}", q(&s(r, 0))),
                None => format!("  {} {}{}{}{}", q(&s(r, 0)), column_type(&s(r, 1), n(r, 2), n(r, 3), n(r, 4)), if yes(r, 6) { format!(" IDENTITY({},{})", s(r, 10), s(r, 11)) } else { String::new() }, if yes(r, 5) { " NULL" } else { " NOT NULL" }, r.get(7).cloned().flatten().map(|d| format!(" DEFAULT {d}")).unwrap_or_default()),
            }).collect();
            let mut more = vec![];
            for i in &indexes {
                let r = idx.iter().find(|r| s(r, 0) == i.name).unwrap();
                let cols_of = |name: &str| idx.iter().filter(|r| s(r, 0) == name).map(|r| format!("{}{}", q(&s(r, 1)), if yes(r, 6) { " DESC" } else { "" })).collect::<Vec<_>>().join(", ");
                let kind = s(r, 5);
                if yes(r, 3) || yes(r, 4) { parts.push(format!("  CONSTRAINT {} {} {kind} ({})", q(&i.name), if yes(r, 3) { "PRIMARY KEY" } else { "UNIQUE" }, cols_of(&i.name))); }
                else { more.push(format!("CREATE {}{kind} INDEX {} ON {full} ({});", if i.unique { "UNIQUE " } else { "" }, q(&i.name), cols_of(&i.name))); }
            }
            for f in &fks {
                let rs = fk.iter().find(|r| s(r, 0) == f.name).map(|r| s(r, 4)).unwrap_or_default();
                parts.push(format!("  CONSTRAINT {} FOREIGN KEY ({}) REFERENCES {}.{} ({})", q(&f.name), f.columns.iter().map(|c| q(c)).collect::<Vec<_>>().join(", "), q(&rs), q(&f.table), f.ref_columns.iter().map(|c| q(c)).collect::<Vec<_>>().join(", ")));
            }
            for c in checks { parts.push(format!("  CONSTRAINT {} CHECK {}", q(&s(c, 0)), s(c, 1))); }
            let mut d = format!("CREATE TABLE {full} (\n{}\n);", parts.join(",\n"));
            for m in more { d.push('\n'); d.push_str(&m); }
            d
        }
    };
    Describe { columns, indexes, fks, ddl }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tiberius::numeric::Numeric;
    use tiberius::time::{Date, DateTime, DateTime2, DateTimeOffset, SmallDateTime, Time};

    #[test]
    fn mssql_values_as_text() {
        assert_eq!(text(&ColumnData::I32(None)), None, "NULL");
        assert_eq!(text(&ColumnData::Bit(Some(true))).as_deref(), Some("true"));
        assert_eq!(text(&ColumnData::I64(Some(-5))).as_deref(), Some("-5"));
        assert_eq!(text(&ColumnData::Numeric(Some(Numeric::new_with_scale(123456, 2)))).as_deref(), Some("1234.56"), "decimals exact");
        assert_eq!(text(&ColumnData::Numeric(Some(Numeric::new_with_scale(-5, 3)))).as_deref(), Some("-0.005"));
        assert_eq!(text(&ColumnData::Numeric(Some(Numeric::new_with_scale(42, 0)))).as_deref(), Some("42"));
        assert_eq!(text(&ColumnData::Binary(Some(vec![0u8, 255, 16].into()))).as_deref(), Some("0x00ff10"));
        assert_eq!(text(&ColumnData::Binary(Some(vec![1u8; 100].into()))).unwrap().len(), 2 + 128, "the first 64 bytes");
        let g = tiberius::Uuid::parse_str("6f9619ff-8b86-d011-b42d-00c04fc964ff").unwrap();
        assert_eq!(text(&ColumnData::Guid(Some(g))).as_deref(), Some("6F9619FF-8B86-D011-B42D-00C04FC964FF"));
        // 2024-02-29 is day 738944 counted from 0001-01-01
        assert_eq!(text(&ColumnData::Date(Some(Date::new(738_944)))).as_deref(), Some("2024-02-29"));
        assert_eq!(date_text(0), "0001-01-01"); assert_eq!(date_text(DAYS_1900), "1900-01-01"); assert_eq!(date_text(719_162), "1970-01-01");
        // datetime: days since 1900, 1/300 s; 45350 = 2024-03-01; 13:14:15.123 ≈ 14296537 fragments
        assert_eq!(text(&ColumnData::DateTime(Some(DateTime::new(45_350, 14_296_537)))).as_deref(), Some("2024-03-01 13:14:15.123"));
        assert_eq!(text(&ColumnData::DateTime(Some(DateTime::new(0, 0)))).as_deref(), Some("1900-01-01 00:00:00"));
        assert_eq!(text(&ColumnData::SmallDateTime(Some(SmallDateTime::new(45_350, 61)))).as_deref(), Some("2024-03-01 01:01:00"));
        let t = Time::new(13 * 3600 * 10_000_000 + 5_000_000, 7);
        assert_eq!(text(&ColumnData::Time(Some(t))).as_deref(), Some("13:00:00.5"));
        assert_eq!(text(&ColumnData::DateTime2(Some(DateTime2::new(Date::new(738_944), Time::new(3600 * 1000, 3))))).as_deref(), Some("2024-02-29 01:00:00"));
        // datetimeoffset: stored in UTC; 23:30 UTC at +08:00 is 07:30 the next day
        let dto = DateTimeOffset::new(DateTime2::new(Date::new(738_944), Time::new((23 * 3600 + 1800) * 10, 1)), 480);
        assert_eq!(text(&ColumnData::DateTimeOffset(Some(dto))).as_deref(), Some("2024-03-01 07:30:00+08:00"));
        let neg = DateTimeOffset::new(DateTime2::new(Date::new(738_944), Time::new(3600, 0)), -330);
        assert_eq!(text(&ColumnData::DateTimeOffset(Some(neg))).as_deref(), Some("2024-02-28 19:30:00-05:30"));
        assert_eq!(text(&ColumnData::String(Some("é".into()))).as_deref(), Some("é"));
    }

    #[test]
    fn mssql_types_names_and_sql() {
        assert_eq!(column_type("nvarchar", 40, 0, 0), "nvarchar(20)"); assert_eq!(column_type("varchar", -1, 0, 0), "varchar(max)");
        assert_eq!(column_type("decimal", 9, 10, 2), "decimal(10,2)"); assert_eq!(column_type("datetime2", 8, 27, 7), "datetime2"); assert_eq!(column_type("datetime2", 7, 23, 3), "datetime2(3)");
        assert_eq!(column_type("int", 4, 10, 0), "int");
        assert_eq!(q("a]b"), "[a]]b]"); assert_eq!(lit("O'Brien"), "N'O''Brien'");
        assert_eq!(page_sql("dbo", "order lines", "qty > 1", Some(("id", true)), 100, 50), "SELECT * FROM [dbo].[order lines] WHERE qty > 1 ORDER BY [id] DESC OFFSET 100 ROWS FETCH NEXT 51 ROWS ONLY");
        assert_eq!(page_sql("s", "t", " ", None, 0, 10), "SELECT * FROM [s].[t] ORDER BY (SELECT NULL) OFFSET 0 ROWS FETCH NEXT 11 ROWS ONLY", "OFFSET needs an ORDER BY");
        assert!(needs_cap("SELECT * FROM orders")); assert!(needs_cap("select a from t order by a;"));
        assert!(!needs_cap("SELECT TOP 5 * FROM orders")); assert!(!needs_cap("SELECT * FROM t ORDER BY a OFFSET 0 ROWS FETCH NEXT 5 ROWS ONLY"));
        assert!(!needs_cap("SELECT * INTO copy FROM orders"), "SELECT INTO copies everything"); assert!(!needs_cap("SELECT 1; SELECT 2")); assert!(!needs_cap("UPDATE t SET a = 1"));
        assert!(only_changes("UPDATE t SET a = 1 WHERE id = 2; DELETE FROM u")); assert!(!only_changes("UPDATE t SET a = 1 OUTPUT inserted.a"));
        assert!(!only_changes("BEGIN TRANSACTION; UPDATE t SET a = 1"), "transaction statements run as a batch"); assert!(!only_changes("EXEC sp_who"));
        assert_eq!(batches("SELECT 1\nGO\n  go  \nSELECT 2\nSELECT 'GO'"), vec!["SELECT 1".to_string(), "SELECT 2\nSELECT 'GO'".to_string()]);
        assert_eq!(type_name(ColumnType::Datetime2), "datetime2"); assert!(type_name(ColumnType::Daten).contains("date"));
    }

    #[test]
    fn mssql_errors_in_plain_words() {
        assert!(friendly("Login failed for user 'sa'. (code 18456)").starts_with("The database refused the user or password. (Login failed"));
        assert!(friendly("Connection refused (os error 61)").starts_with("Nothing answered"));
        assert!(friendly("Connection refused (os error 111)").starts_with("Nothing answered"), "Linux");
        assert!(friendly("Cannot open database \"shop\" requested by the login. The login failed. (code 4060)").contains("database"));
        assert_eq!(friendly("Invalid object name 'x'. (code 208)"), "Invalid object name 'x'. (code 208)");
        let routing = err(tiberius::error::Error::Routing { host: "x.database.windows.net".into(), port: 11000 });
        assert!(routing.contains("x.database.windows.net"), "{routing}");
    }

    #[test]
    fn mssql_describe_and_ddl_from_the_catalog() {
        let r = |v: &[&str]| v.iter().map(|x| if *x == "∅" { None } else { Some(x.to_string()) }).collect::<Vec<_>>();
        // name, type, max_length, precision, scale, nullable, identity, default, comment, computed, seed, increment
        let cols = vec![r(&["id", "int", "4", "10", "0", "false", "true", "∅", "", "∅", "1", "1"]), r(&["email", "nvarchar", "200", "0", "0", "false", "false", "∅", "Where we write", "∅", "∅", "∅"]),
            r(&["total", "decimal", "9", "10", "2", "true", "false", "((0))", "", "∅", "∅", "∅"]), r(&["customer_id", "int", "4", "10", "0", "false", "false", "∅", "", "∅", "∅", "∅"]),
            r(&["twice", "decimal", "9", "11", "2", "true", "false", "∅", "", "([total]*(2))", "∅", "∅"])];
        let idx = vec![r(&["PK_orders", "id", "true", "true", "false", "CLUSTERED", "false"]), r(&["UQ_email", "email", "true", "false", "true", "NONCLUSTERED", "false"]),
            r(&["ix_cust", "customer_id", "false", "false", "false", "NONCLUSTERED", "false"]), r(&["ix_cust", "total", "false", "false", "false", "NONCLUSTERED", "true"])];
        let fk = vec![r(&["FK_cust", "customer_id", "customers", "id", "sales"])];
        let checks = vec![r(&["CK_total", "([total]>=(0))"])];
        let d = describe_from("dbo", "orders", &cols, &idx, &fk, &checks, None);
        assert_eq!((d.columns[0].key.as_str(), d.columns[0].extra.as_str()), ("PRI", "identity"));
        assert_eq!((d.columns[1].key.as_str(), d.columns[1].ty.as_str(), d.columns[1].comment.as_str()), ("UNI", "nvarchar(100)", "Where we write"));
        assert_eq!(d.columns[2].default.as_deref(), Some("((0))")); assert!(d.columns[2].nullable); assert_eq!(d.columns[4].extra, "computed");
        assert_eq!(d.indexes.iter().find(|i| i.name == "ix_cust").unwrap().columns, vec!["customer_id", "total"]);
        assert_eq!(d.fks[0].table, "customers");
        let want = "CREATE TABLE [dbo].[orders] (\n  [id] int IDENTITY(1,1) NOT NULL,\n  [email] nvarchar(100) NOT NULL,\n  [total] decimal(10,2) NULL DEFAULT ((0)),\n  [customer_id] int NOT NULL,\n  [twice] AS ([total]*(2)),\n  CONSTRAINT [PK_orders] PRIMARY KEY CLUSTERED ([id]),\n  CONSTRAINT [UQ_email] UNIQUE NONCLUSTERED ([email]),\n  CONSTRAINT [FK_cust] FOREIGN KEY ([customer_id]) REFERENCES [sales].[customers] ([id]),\n  CONSTRAINT [CK_total] CHECK ([total]>=(0))\n);\nCREATE NONCLUSTERED INDEX [ix_cust] ON [dbo].[orders] ([customer_id], [total] DESC);";
        assert_eq!(d.ddl, want);
        let v = describe_from("dbo", "paid", &cols[..1], &[], &[], &[], Some("CREATE VIEW paid AS SELECT 1 AS id\n".into()));
        assert_eq!(v.ddl, "CREATE VIEW paid AS SELECT 1 AS id");
    }

    #[test]
    fn mssql_login_settings() {
        let c: DbConn = serde_json::from_value(serde_json::json!({"id": "ms", "name": "ms", "engine": "mssql", "host": "db.example", "user": "sa", "database": "shop"})).unwrap();
        let cfg = config(&c, "127.0.0.1", 14330, "pw");
        assert_eq!(cfg.get_addr(), "127.0.0.1:14330", "where the tunnel or the host is, not the saved host");
        assert_eq!(cfg.get_command_timeout(), None, "Tern's own limits");
    }

    #[test]
    fn mssql_unreachable_server_says_so() {
        // a port nobody listens on (bound, then closed)
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let c: DbConn = serde_json::from_value(serde_json::json!({"id": "ms", "name": "ms", "engine": "mssql", "host": "127.0.0.1", "user": "sa"})).unwrap();
        let e = crate::core::remote::rt().block_on(Ms::connect(&c, "127.0.0.1", port, "pw")).err().unwrap();
        assert!(e.starts_with("Nothing answered"), "{e}");
    }

    /// Against a real SQL Server, when TERN_MSSQL_TEST holds where it is, as host:port:user:password[:database]:
    ///   docker run -d --name tern-mssql -e ACCEPT_EULA=Y -e MSSQL_SA_PASSWORD='Tern-test-pw1' -p 127.0.0.1:14333:1433 mcr.microsoft.com/mssql/server:2022-latest
    ///   TERN_MSSQL_TEST='127.0.0.1:14333:sa:Tern-test-pw1' cargo test --no-default-features mssql_live -- --ignored
    #[test]
    #[ignore]
    fn mssql_live_browse_page_run_read_rollback() {
        let Ok(url) = std::env::var("TERN_MSSQL_TEST") else { return };
        let p: Vec<&str> = url.splitn(5, ':').collect();
        let c: DbConn = serde_json::from_value(serde_json::json!({"id": "ms", "name": "ms", "engine": "mssql", "host": p[0], "user": p[2], "database": p.get(4).copied().unwrap_or("")})).unwrap();
        crate::core::remote::rt().block_on(async {
            let mut d = Ms::connect(&c, p[0], p[1].parse().unwrap(), p[3]).await.unwrap();
            d.exec("IF OBJECT_ID('dbo.tern_orders') IS NOT NULL DROP TABLE dbo.tern_orders; IF OBJECT_ID('dbo.tern_customers') IS NOT NULL DROP TABLE dbo.tern_customers").await.unwrap();
            d.exec("CREATE TABLE dbo.tern_customers (id int IDENTITY PRIMARY KEY, email nvarchar(100) NOT NULL UNIQUE)").await.unwrap();
            d.exec("CREATE TABLE dbo.tern_orders (id int IDENTITY PRIMARY KEY, customer_id int NOT NULL REFERENCES dbo.tern_customers(id), total decimal(10,2), paid_at datetime2(0), at_tz datetimeoffset, flag bit, guid uniqueidentifier DEFAULT NEWID(), raw varbinary(10))").await.unwrap();
            let i = d.run("INSERT INTO dbo.tern_customers (email) VALUES (N'a@x'), (N'b@x')", 10, 0).await.unwrap();
            assert_eq!(i.affected, 2);
            d.run("WITH n AS (SELECT TOP 120 ROW_NUMBER() OVER (ORDER BY (SELECT NULL)) AS i FROM sys.all_objects) INSERT INTO dbo.tern_orders (customer_id, total, paid_at, at_tz, flag, raw) SELECT 1 + i % 2, i * 1.25, '2026-01-02 03:04:05', '2026-01-02 03:04:05 +08:00', i % 2, 0x00ff FROM n", 10, 0).await.unwrap();
            assert!(d.databases().await.unwrap().first().map(String::as_str) == Some("dbo"));
            let t = d.tables("dbo").await.unwrap();
            assert_eq!(t.iter().find(|x| x.name == "tern_orders").unwrap().rows, Some(120));
            let ds = d.describe("dbo", "tern_orders").await.unwrap();
            assert_eq!(ds.columns[0].key, "PRI"); assert_eq!(ds.columns[2].ty, "decimal(10,2)"); assert_eq!(ds.fks[0].table, "tern_customers");
            assert!(ds.ddl.starts_with("CREATE TABLE [dbo].[tern_orders]"), "{}", ds.ddl);
            let r = d.run("SELECT * FROM dbo.tern_orders ORDER BY id", 50, 0).await.unwrap();
            assert_eq!(r.rows.len(), 50); assert!(r.more);
            assert_eq!(r.rows[0][2].as_deref(), Some("1.25")); assert_eq!(r.rows[0][3].as_deref(), Some("2026-01-02 03:04:05")); assert_eq!(r.rows[0][4].as_deref(), Some("2026-01-02 03:04:05+08:00"));
            assert_eq!(r.rows[0][5].as_deref(), Some("true")); assert_eq!(r.rows[0][7].as_deref(), Some("0x00ff"));
            assert_eq!(d.run("UPDATE dbo.tern_orders SET total = 0 WHERE customer_id = 1", 10, 0).await.unwrap().affected, 60);
            assert_eq!(d.run("SELECT COUNT(*) FROM dbo.tern_orders", 10, 0).await.unwrap().rows[0][0].as_deref(), Some("120"), "ROWCOUNT was reset");
            let p = d.page("dbo", "tern_orders", "customer_id = 2", Some(("id", true)), 10, 20).await.unwrap();
            assert_eq!(p.rows.len(), 20); assert!(p.more);
            assert_eq!(d.count("dbo", "tern_orders", "customer_id = 2").await.unwrap(), 60);
            assert_eq!(d.rows_touched("DELETE FROM dbo.tern_orders WHERE customer_id = 2").await, Some(60));
            assert!(d.read("DELETE FROM dbo.tern_orders", 10, 5).await.is_err());
            d.read("SELECT * INTO dbo.tern_copy FROM dbo.tern_orders", 10, 5).await.unwrap();
            assert_eq!(d.run("SELECT OBJECT_ID('dbo.tern_copy')", 10, 0).await.unwrap().rows[0][0], None, "the read was rolled back");
            d.begin().await.unwrap();
            d.run("DELETE FROM dbo.tern_orders WHERE customer_id = 2", 10, 0).await.unwrap();
            assert_eq!(d.read("SELECT COUNT(*) FROM dbo.tern_orders", 10, 5).await.unwrap().rows[0][0].as_deref(), Some("60"), "a read inside the open transaction");
            d.end(false).await.unwrap();
            assert_eq!(d.count("dbo", "tern_orders", "").await.unwrap(), 120, "rolled back, and the read's savepoint did not end it early");
            let e = d.run("WAITFOR DELAY '00:00:30'", 10, 1).await.unwrap_err();
            assert!(e.starts_with("Stopped"), "{e}");
            assert_eq!(d.run("SELECT 1", 10, 0).await.unwrap().rows[0][0].as_deref(), Some("1"), "usable after a stop");
            assert!(d.explain("SELECT * FROM dbo.tern_orders WHERE id = 3").await.unwrap().contains("Clustered Index Seek"));
            d.exec("DROP TABLE dbo.tern_orders; DROP TABLE dbo.tern_customers").await.unwrap();
        });
    }
}
