//! Oracle, through Oracle's own client library (Instant Client), loaded only when an Oracle connection is used. The first
//! time, Tern downloads Oracle's free Instant Client "basic lite" from oracle.com into ~/.tern/oracle, and checks it is
//! signed by Oracle before loading it. The left tree shows schemas (the users that own tables); values come back as text.
//! Oracle's calls block, so they run on background threads.
use super::driver::{Col, Column, Describe, ForeignKey, Index, Rows, TableInfo};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// `auto`: commit after each change; `held`: a change waits for Commit (Tern started a transaction), so nothing commits by itself.
pub struct Ora { pub conn: Arc<oracle::Connection>, auto: bool, held: bool }

/// Oracle's signing identity (Developer ID Application: Oracle America, Inc.).
const ORACLE_TEAM: &str = "VB5E2TV963";
fn url() -> &'static str {
    if cfg!(target_arch = "aarch64") { "https://download.oracle.com/otn_software/mac/instantclient/instantclient-basiclite-macos-arm64.dmg" } else { "https://download.oracle.com/otn_software/mac/instantclient/instantclient-basiclite-macos-x64.dmg" }
}
pub fn client_dir() -> PathBuf {
    // tests: their own copy (never the one in your home folder)
    if let Ok(d) = std::env::var("TERN_ORACLE_CLIENT_DIR") { return PathBuf::from(d) }
    PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".tern/oracle/instantclient")
}
/// Oracle's client library: Instant Client of its own on a Mac (downloaded); on Linux the one installed on the machine
/// (`libclntsh.so`, found by the system as usual) or in ~/.tern/oracle/instantclient.
pub fn client_installed() -> bool { client_dir().join(if cfg!(target_os = "macos") { "libclntsh.dylib" } else { "libclntsh.so" }).exists() }

/// Signed by Oracle, untouched.
fn signed_by_oracle(lib: &std::path::Path) -> bool {
    let ok = std::process::Command::new("/usr/bin/codesign").args(["--verify", "--strict"]).arg(lib).status().is_ok_and(|s| s.success());
    let who = std::process::Command::new("/usr/bin/codesign").args(["-dv"]).arg(lib).output().map(|o| String::from_utf8_lossy(&o.stderr).to_string()).unwrap_or_default();
    ok && who.lines().any(|l| l.trim() == format!("TeamIdentifier={ORACLE_TEAM}"))
}

/// (0.15.0) Nothing more to set up for Oracle here: Instant Client downloaded (macOS); on Linux the system's own
/// client is used (the driver says when it is missing).
pub fn client_ready() -> bool { !cfg!(target_os = "macos") || client_installed() }

/// Tern's copy off this machine.
pub fn remove() -> Result<(), String> { crate::core::installs::remove_folder(&client_dir()) }

/// Download and unpack Instant Client (after the person's yes, through core/db/setup.rs: its steps shown on the connection), then check
/// Oracle's signature. (0.15.0) Tern's own HTTPS, never the curl program.
pub fn install(permit: &crate::core::installs::Permit, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<(), String> {
    let dir = client_dir();
    let tmp = dir.with_file_name(format!("download-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp); std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let dmg = tmp.join("ic.dmg");
    let mb = |n: u64| (n + 500_000) / 1_000_000;
    step("Downloading Oracle Instant Client…");
    let got = crate::core::http::download_with(permit, url(), &dmg, Some(cancel), &|got, size| step(&match size { Some(s) if s > 0 => format!("Downloading Oracle Instant Client… {} of {} MB", mb(got), mb(s)), _ => format!("Downloading Oracle Instant Client… {} MB", mb(got)) }));
    if let Err(e) = got { let _ = std::fs::remove_dir_all(&tmp); return Err(format!("Could not download Oracle Instant Client from oracle.com: {e}")) }
    step("Checking Oracle Instant Client…");
    let mnt = tmp.join("mnt");
    let ok = std::process::Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-noautoopen", "-quiet", "-mountpoint"]).arg(&mnt).arg(&dmg).status().is_ok_and(|s| s.success());
    if !ok { let _ = std::fs::remove_dir_all(&tmp); return Err("Could not open the Instant Client download".into()) }
    let out = tmp.join("ic");
    let copied = std::process::Command::new("/usr/bin/ditto").arg(&mnt).arg(&out).status().is_ok_and(|s| s.success());
    let _ = std::process::Command::new("/usr/bin/hdiutil").args(["detach", "-quiet"]).arg(&mnt).status();
    if !copied || !out.join("libclntsh.dylib").exists() { let _ = std::fs::remove_dir_all(&tmp); return Err("The Instant Client download did not have Oracle's library".into()) }
    if !signed_by_oracle(&out.join("libclntsh.dylib")) { let _ = std::fs::remove_dir_all(&tmp); return Err("The downloaded Instant Client is not signed by Oracle: not used".into()) }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.parent().unwrap()).map_err(|e| e.to_string())?;
    std::fs::rename(&out, &dir).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}

static INIT: Mutex<Option<Result<(), String>>> = Mutex::new(None);
/// Instant Client ready to use in this process (downloaded the first time).
pub fn ensure_client() -> Result<(), String> {
    super::setup::wait(super::config::Engine::Oracle)?;
    let mut g = INIT.lock().unwrap();
    if let Some(Ok(())) = g.as_ref() { return Ok(()) }
    #[cfg(not(target_os = "macos"))] { let _ = signed_by_oracle; *g = Some(Ok(())); return Ok(()) } // Linux: Oracle's own installed client (the driver reports when it is missing)
    #[allow(unreachable_code)]
    if !signed_by_oracle(&client_dir().join("libclntsh.dylib")) { return Err(format!("Oracle Instant Client in {} is not signed by Oracle: not loaded. Remove that folder to download it again.", client_dir().display())) }
    let r = oracle::InitParams::new().oracle_client_lib_dir(client_dir()).map_err(err)?.init().map(|_| ()).map_err(err);
    // init can only happen once; a second try in the same run says so, which is fine when the first worked
    let r = match r { Err(e) if e.contains("already") => Ok(()), x => x };
    *g = Some(r.clone());
    r
}

pub fn err(e: impl std::fmt::Display) -> String {
    let s = e.to_string();
    let s = s.trim_start_matches("OCI Error: ").trim_start_matches("DPI Error: ");
    let s = s.split("\nHelp:").next().unwrap_or(s).trim().to_string();
    let l = s.to_lowercase();
    if l.contains("ora-01017") { return format!("The database refused the user or password. ({s})") }
    if l.contains("ora-12541") || l.contains("ora-12543") || l.contains("connection refused") { return "Nothing answered at that host and port (is the database running? is the port right?)".into() }
    if l.contains("ora-12514") { return format!("The server does not know that service name (the Database field, e.g. ORCLPDB1). ({s})") }
    if l.contains("ora-01013") { return "Stopped: you cancelled it, or it ran longer than the time limit.".into() }
    s
}
fn q(n: &str) -> String { super::pg::q(n) }
fn lit(s: &str) -> String { super::pg::lit(s) }
/// A PL/SQL block or stored program keeps its last ";" (plain SQL must not have one).
fn body(sql: &str) -> String {
    let t = sql.trim();
    let w = t.split_whitespace().next().unwrap_or("").to_uppercase();
    let plsql = w == "BEGIN" || w == "DECLARE" || (w == "CREATE" && { let u = t.to_uppercase(); ["PROCEDURE", "FUNCTION", "PACKAGE", "TRIGGER", "TYPE"].iter().any(|k| u.split_whitespace().take(5).any(|x| x == *k)) });
    if plsql { t.trim_end_matches('/').trim().to_string() } else { t.trim_end_matches(';').trim().to_string() }
}

impl Ora {
    async fn on<T: Send + 'static>(&self, f: impl FnOnce(&oracle::Connection) -> Result<T, String> + Send + 'static) -> Result<T, String> {
        let c = self.conn.clone();
        tokio::task::spawn_blocking(move || f(&c)).await.map_err(|e| e.to_string())?
    }
    async fn rows_of(&self, sql: String) -> Result<Vec<Vec<Option<String>>>, String> {
        self.on(move |c| { let rs = c.query(&sql, &[]).map_err(err)?; let mut out = vec![]; for r in rs { let r = r.map_err(err)?; out.push(r.sql_values().iter().map(val).collect()); } Ok(out) }).await
    }
    pub async fn connect(host: &str, port: u16, user: &str, pass: &str, service: &str, schema: Option<&str>, auto: bool) -> Result<Ora, String> {
        if service.trim().is_empty() { return Err("Oracle needs its service name in the Database field (for example ORCLPDB1, or FREEPDB1 for Oracle Free)".into()) }
        let (h, s, u, p, sc) = (host.to_string(), service.trim().to_string(), user.to_string(), pass.to_string(), schema.map(str::to_string));
        let conn = tokio::task::spawn_blocking(move || -> Result<oracle::Connection, String> {
            ensure_client()?;
            let c = oracle::Connector::new(u, p, format!("//{h}:{port}/{s}")).connect().map_err(err)?;
            if let Some(sc) = sc.filter(|x| !x.is_empty()) { c.execute(&format!("ALTER SESSION SET CURRENT_SCHEMA = {}", q(&sc)), &[]).map_err(err)?; }
            Ok(c)
        }).await.map_err(|e| e.to_string())??;
        Ok(Ora { conn: Arc::new(conn), auto, held: false })
    }
    /// The schemas (users) you can see that are not Oracle's own; yours first.
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        Ok(self.rows_of("SELECT username FROM all_users WHERE oracle_maintained = 'N' ORDER BY CASE WHEN username = USER THEN 0 ELSE 1 END, username".into()).await?.into_iter().filter_map(|r| r[0].clone()).collect())
    }
    /// (0.14.0) The schema's functions, procedures and packages (for completion).
    pub async fn routines(&mut self, owner: &str) -> Result<Vec<(String, String)>, String> {
        let r = self.rows_of(format!("SELECT object_name, object_type FROM all_objects WHERE owner = {} AND object_type IN ('FUNCTION','PROCEDURE','PACKAGE') ORDER BY 1 FETCH FIRST 5000 ROWS ONLY", lit(owner))).await?;
        Ok(r.into_iter().map(|x| (x[0].clone().unwrap_or_default(), x[1].clone().unwrap_or_default())).collect())
    }
    pub async fn tables(&mut self, owner: &str) -> Result<Vec<TableInfo>, String> {
        let o = lit(owner);
        let r = self.rows_of(format!("SELECT t.table_name, 'table', TO_CHAR(t.num_rows), c.comments FROM all_tables t LEFT JOIN all_tab_comments c ON c.owner = t.owner AND c.table_name = t.table_name WHERE t.owner = {o} UNION ALL SELECT v.view_name, 'view', NULL, c.comments FROM all_views v LEFT JOIN all_tab_comments c ON c.owner = v.owner AND c.table_name = v.view_name WHERE v.owner = {o} ORDER BY 1")).await?;
        Ok(r.into_iter().map(|x| TableInfo { name: x[0].clone().unwrap_or_default(), kind: x[1].clone().unwrap_or_default(), rows: x[2].as_deref().and_then(|n| n.parse().ok()), comment: x[3].clone().unwrap_or_default() }).collect())
    }
    pub async fn describe(&mut self, owner: &str, table: &str) -> Result<Describe, String> {
        let (o, t) = (lit(owner), lit(table));
        let cols = self.rows_of(format!("SELECT c.column_name, c.data_type || CASE WHEN c.data_type IN ('VARCHAR2','NVARCHAR2','CHAR','NCHAR','RAW') THEN '(' || c.char_length || ')' WHEN c.data_type = 'NUMBER' AND c.data_precision IS NOT NULL THEN '(' || c.data_precision || ',' || c.data_scale || ')' ELSE '' END, c.nullable, cc.comments, c.identity_column FROM all_tab_columns c LEFT JOIN all_col_comments cc ON cc.owner = c.owner AND cc.table_name = c.table_name AND cc.column_name = c.column_name WHERE c.owner = {o} AND c.table_name = {t} ORDER BY c.column_id")).await?;
        // defaults are LONG in Oracle's catalog: read on their own, a failure leaves them empty
        let defaults = self.rows_of(format!("SELECT column_name, data_default FROM all_tab_columns WHERE owner = {o} AND table_name = {t} AND data_default IS NOT NULL")).await.unwrap_or_default();
        let keys = self.rows_of(format!("SELECT cc.column_name, c.constraint_type FROM all_constraints c JOIN all_cons_columns cc ON cc.owner = c.owner AND cc.constraint_name = c.constraint_name WHERE c.owner = {o} AND c.table_name = {t} AND c.constraint_type IN ('P','U')")).await?;
        let idx = self.rows_of(format!("SELECT i.index_name, ic.column_name, i.uniqueness FROM all_indexes i JOIN all_ind_columns ic ON ic.index_owner = i.owner AND ic.index_name = i.index_name WHERE i.table_owner = {o} AND i.table_name = {t} ORDER BY i.index_name, ic.column_position")).await?;
        let fk = self.rows_of(format!("SELECT c.constraint_name, cc.column_name, rc.table_name, rcc.column_name FROM all_constraints c JOIN all_cons_columns cc ON cc.owner = c.owner AND cc.constraint_name = c.constraint_name JOIN all_constraints rc ON rc.owner = c.r_owner AND rc.constraint_name = c.r_constraint_name JOIN all_cons_columns rcc ON rcc.owner = rc.owner AND rcc.constraint_name = rc.constraint_name AND rcc.position = cc.position WHERE c.owner = {o} AND c.table_name = {t} AND c.constraint_type = 'R' ORDER BY c.constraint_name, cc.position")).await?;
        let key_of = |c: &str| keys.iter().filter(|k| k[0].as_deref() == Some(c)).map(|k| if k[1].as_deref() == Some("P") { "PRI" } else { "UNI" }).min_by_key(|k| if *k == "PRI" { 0 } else { 1 }).unwrap_or("").to_string();
        let columns: Vec<Column> = cols.iter().map(|c| { let name = c[0].clone().unwrap_or_default();
            Column { key: key_of(&name), ty: c[1].clone().unwrap_or_default(), nullable: c[2].as_deref() == Some("Y"), default: defaults.iter().find(|d| d[0].as_deref() == Some(name.as_str())).and_then(|d| d[1].clone()).map(|d| d.trim().to_string()), extra: if c[4].as_deref() == Some("YES") { "identity".into() } else { String::new() }, comment: c[3].clone().unwrap_or_default(), name } }).collect();
        let mut indexes: Vec<Index> = vec![];
        for r in idx { let (n, c, u) = (r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default(), r[2].as_deref() == Some("UNIQUE")); match indexes.iter_mut().find(|i| i.name == n) { Some(i) => i.columns.push(c), None => indexes.push(Index { name: n, columns: vec![c], unique: u }) } }
        let mut fks: Vec<ForeignKey> = vec![];
        for r in fk { let (n, c, rt, rc) = (r[0].clone().unwrap_or_default(), r[1].clone().unwrap_or_default(), r[2].clone().unwrap_or_default(), r[3].clone().unwrap_or_default()); match fks.iter_mut().find(|f| f.name == n) { Some(f) => { f.columns.push(c); f.ref_columns.push(rc); } None => fks.push(ForeignKey { name: n, columns: vec![c], table: rt, ref_columns: vec![rc] }) } }
        let ddl = self.rows_of(format!("SELECT DBMS_METADATA.GET_DDL(CASE WHEN EXISTS (SELECT 1 FROM all_views WHERE owner = {o} AND view_name = {t}) THEN 'VIEW' ELSE 'TABLE' END, {t}, {o}) FROM dual")).await.ok().and_then(|r| r.into_iter().next()).and_then(|r| r[0].clone()).map(|d| d.trim().to_string()).unwrap_or_default();
        Ok(Describe { columns, indexes, fks, ddl })
    }
    /// One statement: its rows as text, at most `limit` (Oracle needs no LIMIT: only that many are fetched).
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let sql = body(sql);
        let commit_after = self.auto && !self.held;
        let st = super::safety::classify(&sql);
        if st.kind == super::safety::Kind::Tx { match st.verb.as_str() { "COMMIT" | "ROLLBACK" => self.held = false, _ => {} } }
        self.on(move |c| {
            let t0 = std::time::Instant::now();
            if timeout_s > 0 { let _ = c.set_call_timeout(Some(std::time::Duration::from_secs(timeout_s as u64))); }
            let r = (|| -> Result<Rows, String> {
                let mut st = c.statement(&sql).fetch_array_size(200).build().map_err(err)?;
                if st.is_query() {
                    let rs = st.query(&[]).map_err(err)?;
                    let cols: Vec<Col> = rs.column_info().iter().map(|i| Col { name: i.name().to_string(), ty: i.oracle_type().to_string().to_lowercase() }).collect();
                    let mut rows = vec![]; let mut more = false;
                    for row in rs { let row = row.map_err(err)?; if rows.len() >= limit { more = true; break } rows.push(row.sql_values().iter().map(val).collect()); }
                    Ok(Rows { cols, rows, affected: 0, more, ms: t0.elapsed().as_millis() as u64, last_id: None, ..Default::default() })
                } else {
                    st.execute(&[]).map_err(err)?;
                    // auto commit: each change is saved at once (unless it waits for Commit)
                    if commit_after { c.commit().map_err(err)?; }
                    Ok(Rows { cols: vec![], rows: vec![], affected: st.row_count().unwrap_or(0), more: false, ms: t0.elapsed().as_millis() as u64, last_id: None, ..Default::default() })
                }
            })();
            if timeout_s > 0 { let _ = c.set_call_timeout(None); }
            r
        }).await
    }
    /// Claude's reads: a read-only transaction (the server refuses any change), one statement, capped.
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        super::safety::read_only_ok(sql)?;
        self.on(|c| { let _ = c.rollback(); c.execute("SET TRANSACTION READ ONLY", &[]).map(|_| ()).map_err(err) }).await?;
        let r = self.run(sql, limit, timeout_s.max(1)).await;
        let _ = self.on(|c| c.rollback().map_err(err)).await;
        r
    }
    pub async fn page(&mut self, owner: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        let mut sql = format!("SELECT * FROM {}.{}", q(owner), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        if let Some((c, desc)) = order { sql.push_str(&format!(" ORDER BY {} {}", q(c), if desc { "DESC" } else { "ASC" })); }
        sql.push_str(&format!(" OFFSET {offset} ROWS FETCH NEXT {} ROWS ONLY", limit + 1));
        let mut r = self.run(&sql, limit, 30).await?;
        if r.rows.len() > limit { r.rows.truncate(limit); r.more = true; }
        Ok(r)
    }
    pub async fn count(&mut self, owner: &str, table: &str, filter: &str) -> Result<u64, String> {
        let mut sql = format!("SELECT COUNT(*) FROM {}.{}", q(owner), q(table));
        if !filter.trim().is_empty() { sql.push_str(&format!(" WHERE {filter}")); }
        Ok(self.rows_of(sql).await?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok()).unwrap_or(0))
    }
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> {
        let (table, cond) = super::driver::touched_parts(sql)?;
        self.rows_of(format!("SELECT COUNT(*) FROM {table} WHERE {cond}")).await.ok()?.first().and_then(|r| r[0].as_deref()).and_then(|n| n.parse().ok())
    }
    /// Commit / roll back (then back to this connection's commit mode), or any statement.
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> {
        let s = sql.trim().trim_end_matches(';').to_uppercase();
        if s == "COMMIT" || s == "ROLLBACK" { self.held = false; }
        let sql = body(sql);
        self.on(move |c| match s.as_str() {
            "COMMIT" => c.commit().map_err(err),
            "ROLLBACK" => c.rollback().map_err(err),
            _ => c.execute(&sql, &[]).map(|_| ()).map_err(err),
        }).await
    }
    /// A transaction for changes that wait for Commit (Oracle has no BEGIN: Tern just stops committing by itself until then).
    pub async fn begin(&mut self) -> Result<(), String> { self.held = true; Ok(()) }
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> {
        let sql = body(sql);
        self.on(move |c| {
            c.execute(&format!("EXPLAIN PLAN SET STATEMENT_ID = 'tern' FOR {sql}"), &[]).map_err(err)?;
            let rs = c.query("SELECT plan_table_output FROM TABLE(DBMS_XPLAN.DISPLAY(NULL, 'tern', 'TYPICAL'))", &[]).map_err(err)?;
            let mut out = vec![]; for r in rs { let r = r.map_err(err)?; if let Some(v) = val(&r.sql_values()[0]) { out.push(v); } }
            let _ = c.execute("DELETE FROM plan_table WHERE statement_id = 'tern'", &[]);
            Ok(out.join("\n"))
        }).await
    }
}

/// A value as text (None: NULL); binary as a short note.
fn val(v: &oracle::SqlValue) -> Option<String> {
    if v.is_null().unwrap_or(false) { return None }
    match v.get::<String>() { Ok(s) => Some(s), Err(_) => Some(match v.get::<Vec<u8>>() { Ok(b) => format!("<binary, {} bytes>", b.len()), Err(_) => "<value>".into() }) }
}
