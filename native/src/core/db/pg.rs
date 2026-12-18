//! PostgreSQL: the same things as MariaDB/MySQL (driver.rs), in PostgreSQL's words. The left tree shows a connection's
//! schemas (its "databases" level); values come back as text (the simple query protocol), column types from a prepare.
//! Inside an open transaction every statement runs behind a savepoint, so an error never spoils the changes waiting for
//! Commit (PostgreSQL would otherwise refuse everything until a rollback). Encryption like psql's sslmode=prefer.
use super::driver::{Col, Column, Describe, ForeignKey, Index, Rows, TableInfo};
use std::sync::Arc;
use tokio_postgres::{Client, SimpleQueryMessage};

pub struct Pg { pub client: Client, pub cancel: tokio_postgres::CancelToken, in_tx: bool, /** (0.14.0) TimescaleDB installed (asked once) */ ts: Option<bool>, /** (0.14.0) QuestDB (its own paging, no transactions) */ pub quest: bool }

/// psql's sslmode=prefer: encrypted when the server offers it, its certificate not checked (as psql does by default).
#[derive(Debug)]
struct AnyCert;
impl rustls::client::danger::ServerCertVerifier for AnyCert {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> { Ok(rustls::client::danger::ServerCertVerified::assertion()) }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { rustls::crypto::verify_tls12_signature(m, c, d, &rustls::crypto::ring::default_provider().signature_verification_algorithms) }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> { rustls::crypto::verify_tls13_signature(m, c, d, &rustls::crypto::ring::default_provider().signature_verification_algorithms) }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> { rustls::crypto::ring::default_provider().signature_verification_algorithms.supported_schemes() }
}
pub fn tls() -> tokio_postgres_rustls::MakeRustlsConnect {
    let cfg = rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider())).with_safe_default_protocol_versions().expect("tls versions")
        .dangerous().with_custom_certificate_verifier(Arc::new(AnyCert)).with_no_client_auth();
    tokio_postgres_rustls::MakeRustlsConnect::new(cfg)
}

/// "name" quoted for PostgreSQL (and Oracle).
pub fn q(name: &str) -> String { format!("\"{}\"", name.replace('"', "\"\"")) }
/// 'text' as a PostgreSQL literal.
pub fn lit(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }

fn err(e: tokio_postgres::Error) -> String {
    let m = e.as_db_error().map(|d| match d.detail() { Some(x) => format!("{} ({x})", d.message()), None => d.message().to_string() }).unwrap_or_else(|| e.to_string());
    friendly(&m)
}
pub fn friendly(m: &str) -> String {
    let l = m.to_lowercase();
    if l.contains("password authentication failed") || l.contains("no pg_hba.conf entry") { return format!("The database refused the user or password. ({m})") }
    if l.contains("connection refused") || l.contains("os error 61") { return "Nothing answered at that host and port (is the database running? is the port right?)".into() }
    if l.contains("does not exist") && l.contains("database") { return format!("That database does not exist on the server. ({m})") }
    if l.contains("canceling statement due to user request") || l.contains("statement timeout") { return "Stopped: it ran longer than the time limit (or you cancelled it).".into() }
    m.to_string()
}

/// The readable name of a PostgreSQL type.
fn type_name(t: &str) -> String {
    let base = t.trim_start_matches('_');
    let n = match base { "int2" => "smallint", "int4" => "integer", "int8" => "bigint", "float4" => "real", "float8" => "double", "bool" => "boolean", "bpchar" => "char", "timestamptz" => "timestamptz", x => x };
    if t.starts_with('_') { format!("{n}[]") } else { n.to_string() }
}

impl Pg {
    pub async fn connect(host: &str, port: u16, user: &str, pass: &str, db: &str, schema: Option<&str>) -> Result<Pg, String> {
        let mut c = tokio_postgres::Config::new();
        c.host(host).port(port).user(user).password(pass).dbname(if db.is_empty() { "postgres" } else { db }).application_name("Tern").connect_timeout(std::time::Duration::from_secs(15))
            .ssl_mode(tokio_postgres::config::SslMode::Prefer);
        let (client, conn) = c.connect(tls()).await.map_err(err)?;
        tokio::spawn(async move { let _ = conn.await; });
        let cancel = client.cancel_token();
        let mut p = Pg { client, cancel, in_tx: false, ts: None, quest: false };
        // (0.14.0) QuestDB speaks the protocol but pages with LIMIT lo, hi (no OFFSET)
        p.quest = p.client.simple_query("SELECT version()").await.ok().is_some_and(|m| m.iter().any(|x| matches!(x, SimpleQueryMessage::Row(r) if r.get(0).is_some_and(|v| v.to_lowercase().contains("questdb")))));
        if let Some(s) = schema.filter(|s| !s.is_empty()) { p.client.simple_query(&format!("SET search_path TO {}, public", q(s))).await.map_err(err)?; }
        Ok(p)
    }
    /// A query as text rows; inside a transaction behind a savepoint (an error does not spoil what waits for Commit).
    async fn sq(&mut self, sql: &str) -> Result<Vec<SimpleQueryMessage>, String> {
        if !self.in_tx { return self.client.simple_query(sql).await.map_err(err) }
        self.client.simple_query("SAVEPOINT tern_s").await.map_err(err)?;
        match self.client.simple_query(sql).await {
            Ok(r) => { let _ = self.client.simple_query("RELEASE SAVEPOINT tern_s").await; Ok(r) }
            Err(e) => { let _ = self.client.simple_query("ROLLBACK TO SAVEPOINT tern_s").await; Err(err(e)) }
        }
    }
    /// (review 0.14.0) A catalog query QuestDB cannot answer gives nothing there; elsewhere its error stays an error.
    async fn rows_soft(&mut self, sql: &str) -> Result<Vec<Vec<Option<String>>>, String> { match self.rows_of(sql).await { Err(_) if self.quest => Ok(vec![]), r => r } }
    async fn rows_of(&mut self, sql: &str) -> Result<Vec<Vec<Option<String>>>, String> {
        Ok(self.sq(sql).await?.into_iter().filter_map(|m| match m { SimpleQueryMessage::Row(r) => Some((0..r.len()).map(|i| r.get(i).map(str::to_string)).collect()), _ => None }).collect())
    }
    /// The schemas of this database ("public" first): the level under a connection in the tree.
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        Ok(self.rows_of("SELECT nspname FROM pg_namespace WHERE nspname NOT IN ('pg_catalog','information_schema','pg_toast') AND nspname NOT LIKE 'pg_temp_%' AND nspname NOT LIKE 'pg_toast_temp_%' AND nspname NOT LIKE '\\_timescaledb\\_%' AND nspname NOT LIKE 'timescaledb\\_%' ORDER BY nspname <> 'public', nspname").await?.into_iter().filter_map(|r| r[0].clone()).collect())
    }
    /// (0.14.0) The schema's functions and procedures (for completion).
    pub async fn routines(&mut self, schema: &str) -> Result<Vec<(String, String)>, String> {
        let r = self.rows_of(&format!("SELECT DISTINCT p.proname, CASE p.prokind WHEN 'p' THEN 'PROCEDURE' WHEN 'a' THEN 'AGGREGATE' ELSE 'FUNCTION' END FROM pg_proc p JOIN pg_namespace n ON n.oid = p.pronamespace WHERE n.nspname = {} ORDER BY 1 LIMIT 5000", lit(schema))).await?;
        Ok(r.into_iter().map(|x| (x[0].clone().unwrap_or_default(), x[1].clone().unwrap_or_default())).collect())
    }
    pub async fn tables(&mut self, schema: &str) -> Result<Vec<TableInfo>, String> {
        let q = |comments: bool| format!("SELECT c.relname, c.relkind::text, c.reltuples::bigint::text, {} FROM pg_class c JOIN pg_namespace n ON n.oid = c.relnamespace WHERE n.nspname = {} AND c.relkind IN ('r','p','v','m','f') ORDER BY c.relname", if comments { "coalesce(obj_description(c.oid, 'pg_class'), '')" } else { "''" }, lit(schema));
        // (0.14.0) QuestDB and others without obj_description: the tables without their comments
        let r = match self.rows_of(&q(true)).await { Ok(r) => r, Err(e) if e.contains("obj_description") || self.quest => self.rows_of(&q(false)).await?, Err(e) => return Err(e) };
        let mut out: Vec<TableInfo> = r.into_iter().map(|x| TableInfo { name: x[0].clone().unwrap_or_default(), kind: if matches!(x[1].as_deref(), Some("v") | Some("m")) { "view".into() } else { "table".into() }, rows: x[2].as_deref().and_then(|n| n.parse::<i64>().ok()).filter(|n| *n >= 0).map(|n| n as u64), comment: x[3].clone().unwrap_or_default() }).collect();
        // (0.14.0) TimescaleDB: its hypertables say so, with their chunks (a database without the extension: nothing asked)
        if self.timescale().await { if let Ok(h) = self.rows_of(&format!("SELECT hypertable_name, num_chunks::text FROM timescaledb_information.hypertables WHERE hypertable_schema = {}", lit(schema))).await {
            for row in h { if let Some(t) = out.iter_mut().find(|t| Some(&t.name) == row[0].as_ref()) { t.kind = "hypertable".into(); let n = row[1].clone().unwrap_or_default(); t.comment = if t.comment.is_empty() { format!("{n} chunks") } else { format!("{n} chunks — {}", t.comment) }; } }
        } }
        Ok(out)
    }
    /// (0.14.0) The TimescaleDB extension is installed in this database (asked once per session).
    async fn timescale(&mut self) -> bool {
        if let Some(b) = self.ts { return b }
        let b = self.rows_of("SELECT 1 FROM pg_extension WHERE extname = 'timescaledb'").await.map(|r| !r.is_empty()).unwrap_or(false);
        self.ts = Some(b); b
    }
    pub async fn describe(&mut self, schema: &str, table: &str) -> Result<Describe, String> {
        let (s, t) = (lit(schema), lit(table));
        let cols = self.rows_of(&format!("SELECT c.column_name::text, CASE WHEN c.data_type IN ('USER-DEFINED','ARRAY') THEN c.udt_name::text ELSE c.data_type::text END || coalesce('(' || c.character_maximum_length || ')', CASE WHEN c.data_type = 'numeric' AND c.numeric_precision IS NOT NULL THEN '(' || c.numeric_precision || ',' || c.numeric_scale || ')' ELSE '' END), c.is_nullable::text, c.column_default::text, coalesce(col_description(format('%I.%I', c.table_schema, c.table_name)::regclass, c.ordinal_position), '') FROM information_schema.columns c WHERE c.table_schema = {s} AND c.table_name = {t} ORDER BY c.ordinal_position")).await;
        // (0.14.0) QuestDB's catalog is smaller: name, type, nullable, default
        let cols = match cols { Ok(c) => c, Err(e) if !self.quest => return Err(e), Err(_) => self.rows_of(&format!("SELECT column_name, data_type, is_nullable, column_default, '' FROM information_schema.columns WHERE table_schema = {s} AND table_name = {t} ORDER BY ordinal_position")).await? };
        let keys = self.rows_soft(&format!("SELECT kcu.column_name::text, tc.constraint_type::text FROM information_schema.table_constraints tc JOIN information_schema.key_column_usage kcu ON kcu.constraint_name = tc.constraint_name AND kcu.table_schema = tc.table_schema AND kcu.table_name = tc.table_name WHERE tc.table_schema = {s} AND tc.table_name = {t} AND tc.constraint_type IN ('PRIMARY KEY','UNIQUE')")).await?;
        let idx = self.rows_soft(&format!("SELECT i.relname, a.attname, ix.indisunique::text FROM pg_index ix JOIN pg_class tb ON tb.oid = ix.indrelid JOIN pg_class i ON i.oid = ix.indexrelid JOIN pg_namespace n ON n.oid = tb.relnamespace JOIN LATERAL unnest(ix.indkey) WITH ORDINALITY k(attnum, ord) ON true JOIN pg_attribute a ON a.attrelid = tb.oid AND a.attnum = k.attnum WHERE n.nspname = {s} AND tb.relname = {t} ORDER BY i.relname, k.ord")).await?;
        let fk = self.rows_soft(&format!("SELECT con.conname, a.attname, rt.relname, ra.attname FROM pg_constraint con JOIN pg_class tb ON tb.oid = con.conrelid JOIN pg_namespace n ON n.oid = tb.relnamespace JOIN pg_class rt ON rt.oid = con.confrelid JOIN LATERAL unnest(con.conkey, con.confkey) WITH ORDINALITY k(a1, a2, ord) ON true JOIN pg_attribute a ON a.attrelid = tb.oid AND a.attnum = k.a1 JOIN pg_attribute ra ON ra.attrelid = rt.oid AND ra.attnum = k.a2 WHERE con.contype = 'f' AND n.nspname = {s} AND tb.relname = {t} ORDER BY con.conname, k.ord")).await?;
        let key_of = |c: &str| keys.iter().filter(|k| k[0].as_deref() == Some(c)).map(|k| if k[1].as_deref() == Some("PRIMARY KEY") { "PRI" } else { "UNI" }).min_by_key(|k| if *k == "PRI" { 0 } else { 1 }).unwrap_or("").to_string();
        let columns: Vec<Column> = cols.iter().map(|c| { let name = c[0].clone().unwrap_or_default(); let default = c[3].clone();
            Column { key: key_of(&name), ty: type_name(c[1].as_deref().unwrap_or("")), nullable: c[2].as_deref() == Some("YES"), extra: if default.as_deref().is_some_and(|d| d.starts_with("nextval(")) { "serial".into() } else { String::new() }, default, comment: c[4].clone().unwrap_or_default(), name } }).collect();
        let mut indexes: Vec<Index> = vec![];
        for r in idx { let (n, c, u) = (r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default(), r[2].as_deref() == Some("true")); match indexes.iter_mut().find(|i| i.name == n) { Some(i) => i.columns.push(c), None => indexes.push(Index { name: n, columns: vec![c], unique: u }) } }
        let mut fks: Vec<ForeignKey> = vec![];
        for r in fk { let (n, c, rt, rc) = (r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default(), r[2].clone().unwrap_or_default(), r[3].clone().unwrap_or_default()); match fks.iter_mut().find(|f| f.name == n) { Some(f) => { f.columns.push(c); f.ref_columns.push(rc); } None => fks.push(ForeignKey { name: n, columns: vec![c], table: rt, ref_columns: vec![rc] }) } }
        // PostgreSQL has no SHOW CREATE TABLE: the definition is put together from the catalog
        let ddl = match self.rows_of(&format!("SELECT pg_get_viewdef(format('%I.%I', {s}, {t})::regclass, true) WHERE EXISTS (SELECT 1 FROM pg_views WHERE schemaname = {s} AND viewname = {t})")).await.ok().and_then(|r| r.first().cloned()).and_then(|r| r[0].clone()) {
            Some(v) => format!("CREATE VIEW {}.{} AS\n{v}", q(schema), q(table)),
            None => {
                let cons = self.rows_soft(&format!("SELECT conname, pg_get_constraintdef(oid) FROM pg_constraint WHERE conrelid = format('%I.%I', {s}, {t})::regclass ORDER BY contype <> 'p', conname")).await?;
                let ixs = self.rows_soft(&format!("SELECT indexdef FROM pg_indexes WHERE schemaname = {s} AND tablename = {t} AND indexname NOT IN (SELECT conname FROM pg_constraint WHERE conrelid = format('%I.%I', {s}, {t})::regclass)")).await?;
                let mut parts: Vec<String> = cols.iter().map(|c| format!("  {} {}{}{}", q(c[0].as_deref().unwrap_or("")), c[1].as_deref().unwrap_or(""), c[3].as_ref().map(|d| format!(" DEFAULT {d}")).unwrap_or_default(), if c[2].as_deref() == Some("NO") { " NOT NULL" } else { "" })).collect();
                parts.extend(cons.iter().map(|c| format!("  CONSTRAINT {} {}", q(c[0].as_deref().unwrap_or("")), c[1].as_deref().unwrap_or(""))));
                let mut d = format!("CREATE TABLE {}.{} (\n{}\n);", q(schema), q(table), parts.join(",\n"));
                for i in ixs { if let Some(x) = &i[0] { d.push_str(&format!("\n{x};")); } }
                d
            }
        };
        // (0.14.0) a TimescaleDB hypertable: its chunks (newest first) after the definition
        let mut ddl = ddl;
        if self.timescale().await { if let Ok(ch) = self.rows_of(&format!("SELECT chunk_schema || '.' || chunk_name, coalesce(range_start::text, range_start_integer::text, ''), coalesce(range_end::text, range_end_integer::text, ''), is_compressed::text FROM timescaledb_information.chunks WHERE hypertable_schema = {} AND hypertable_name = {} ORDER BY range_start DESC NULLS LAST LIMIT 200", lit(schema), lit(table))).await {
            if !ch.is_empty() { ddl.push_str(&format!("\n\n-- TimescaleDB hypertable: {} chunk{} (newest first)\n", ch.len(), if ch.len() == 1 { "" } else { "s" })); for c in ch { ddl.push_str(&format!("-- {}  {} … {}{}\n", c[0].as_deref().unwrap_or(""), c[1].as_deref().unwrap_or(""), c[2].as_deref().unwrap_or(""), if c[3].as_deref() == Some("true") { "  (compressed)" } else { "" })); } }
        } }
        Ok(Describe { columns, indexes, fks, ddl })
    }
    /// One statement (or a script): the rows of its last result as text, at most `limit` (a plain SELECT gets a LIMIT).
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let t0 = std::time::Instant::now();
        let st = super::safety::classify(sql);
        let base = sql.trim().trim_end_matches(';').trim();
        let read = st.kind == super::safety::Kind::Read;
        let capped = if read && st.verb == "SELECT" && !base.to_uppercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == "LIMIT" || w == "FETCH") { format!("{base} LIMIT {}", limit + 1) } else { base.to_string() };
        // column types (a plain read only; any error here is not the statement's)
        let types: Vec<String> = if read { self.client.prepare(&capped).await.map(|s| s.columns().iter().map(|c| c.type_().name().to_string()).collect()).unwrap_or_default() } else { vec![] };
        if timeout_s > 0 && read { let _ = self.client.simple_query(&format!("SET statement_timeout = {}", timeout_s * 1000)).await; }
        let res = self.sq(&capped).await;
        if timeout_s > 0 && read { let _ = self.client.simple_query("SET statement_timeout = 0").await; }
        let mut cols: Vec<Col> = vec![]; let mut rows = vec![]; let mut affected = 0; let mut more = false;
        for m in res? {
            match m {
                SimpleQueryMessage::RowDescription(d) => { cols = d.iter().enumerate().map(|(i, c)| Col { name: c.name().to_string(), ty: types.get(i).map(|t| type_name(t)).unwrap_or_default() }).collect(); rows.clear(); more = false; }
                SimpleQueryMessage::Row(r) => { if rows.len() >= limit { more = true; continue } rows.push((0..r.len()).map(|i| r.get(i).map(|v| if types.get(i).map(String::as_str) == Some("bool") { if v == "t" { "true".into() } else { "false".into() } } else { v.to_string() })).collect()); }
                SimpleQueryMessage::CommandComplete(n) => affected += n,
                _ => {}
            }
        }
        if !cols.is_empty() { affected = 0; }
        self.track(&st);
        Ok(Rows { cols, rows, affected, more, ms: t0.elapsed().as_millis() as u64, last_id: None , ..Default::default() })
    }
    /// What the user's own transaction statements do to the savepoint guard.
    fn track(&mut self, st: &super::safety::Statement) {
        if st.kind == super::safety::Kind::Tx { match st.verb.as_str() { "BEGIN" | "START" => self.in_tx = true, "COMMIT" | "ROLLBACK" | "END" | "ABORT" => if !st.text.to_uppercase().contains(" TO ") { self.in_tx = false }, _ => {} } }
    }
    /// Claude's reads: a read-only transaction (the server refuses any change), one statement, capped.
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        super::safety::read_only_ok(sql)?;
        self.client.simple_query("BEGIN READ ONLY").await.map_err(err)?;
        let _ = self.client.simple_query(&format!("SET LOCAL statement_timeout = {}", timeout_s.max(1) * 1000)).await;
        let was = std::mem::replace(&mut self.in_tx, false);
        let r = self.run(sql, limit, 0).await;
        self.in_tx = was;
        let _ = self.client.simple_query("ROLLBACK").await;
        r
    }
    pub async fn page(&mut self, schema: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        let mut sql = format!("SELECT * FROM {}.{}", q(schema), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        if let Some((c, desc)) = order { sql.push_str(&format!(" ORDER BY {} {}", q(c), if desc { "DESC" } else { "ASC" })); }
        if self.quest { sql.push_str(&format!(" LIMIT {offset}, {}", offset + limit as u64 + 1)); } else { sql.push_str(&format!(" LIMIT {} OFFSET {offset}", limit + 1)); }
        let mut r = self.run(&sql, limit, 30).await?;
        if r.rows.len() > limit { r.rows.truncate(limit); r.more = true; }
        Ok(r)
    }
    pub async fn count(&mut self, schema: &str, table: &str, filter: &str) -> Result<u64, String> {
        let mut sql = format!("SELECT count(*) FROM {}.{}", q(schema), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        Ok(self.rows_of(&sql).await?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok()).unwrap_or(0))
    }
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> {
        let (table, cond) = super::driver::touched_parts(sql)?;
        self.rows_of(&format!("SELECT count(*) FROM {table} WHERE {cond}")).await.ok()?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok())
    }
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> {
        let st = super::safety::classify(sql);
        // transaction control itself never runs behind the savepoint
        let r = if st.kind == super::safety::Kind::Tx { self.client.simple_query(sql).await.map(|_| ()).map_err(err) } else { self.sq(sql).await.map(|_| ()) };
        if r.is_ok() || st.verb == "ROLLBACK" { self.track(&st); }
        r
    }
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> {
        let q = sql.trim().trim_end_matches(';');
        // (0.14.0) CockroachDB, QuestDB and others have no JSON plan: their own EXPLAIN text
        match self.rows_of(&format!("EXPLAIN (FORMAT JSON) {q}")).await {
            Ok(r) => Ok(r.into_iter().filter_map(|r| r[0].clone()).collect::<Vec<_>>().join("\n")),
            Err(_) => Ok(self.rows_of(&format!("EXPLAIN {q}")).await?.into_iter().map(|r| r.into_iter().flatten().collect::<Vec<_>>().join("  ")).collect::<Vec<_>>().join("\n")),
        }
    }
}
