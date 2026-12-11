//! Open connections (with their SSH tunnels), shared by the panel, the consoles and Claude. Calls run on the network
//! runtime and answer through the window's queue (never waiting while drawing). Manual commit keeps a transaction open
//! per connection, with the number of changes waiting for Commit.
use super::config::DbConn;
use super::driver::{Db, Describe, Rows, TableInfo};
use super::tunnel::Tunnel;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::Mutex as AMutex;

/// What the window hears back.
#[derive(Clone, Debug)]
pub enum DbUi {
    Connected { conn: String, databases: Vec<String> },
    Failed { conn: String, err: String },
    Tables { conn: String, db: String, tables: Vec<TableInfo> },
    Describe { conn: String, db: String, table: String, d: Box<Describe> },
    /// a result for a tab (a table page, a console statement)
    Result { conn: String, tab: String, r: Result<Rows, String> },
    Count { conn: String, tab: String, n: u64 },
    /// manual commit: a transaction is open with this many changes (0 / not open: nothing waits)
    Tx { conn: String, open: bool, pending: u32 },
    Note { conn: String, text: String },
}

pub struct Open { pub db: AMutex<Db>, pub conn_id: u32, pub tunnel: Mutex<Option<Tunnel>>, pub cfg: DbConn, pub host: String, pub port: u16, pub pass: String, pub tx: Mutex<(bool, u32)> }

static OPEN: Mutex<Option<HashMap<String, Arc<Open>>>> = Mutex::new(None);
static UI: Mutex<Option<Box<dyn Fn(DbUi) + Send>>> = Mutex::new(None);
pub fn set_ui(f: impl Fn(DbUi) + Send + 'static) { *UI.lock().unwrap() = Some(Box::new(f)); }
pub fn emit(ev: DbUi) { if let Some(f) = UI.lock().unwrap().as_ref() { f(ev) } }

pub fn is_open(id: &str) -> bool { OPEN.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(id)) }

/// Connect (through SSH when set), then the databases are listed.
pub async fn connect(cfg: DbConn, pass: String) -> Result<Arc<Open>, String> {
    if let Some(o) = OPEN.lock().unwrap().as_ref().and_then(|m| m.get(&cfg.id).cloned()) { return Ok(o) }
    let (host, port, tunnel) = match &cfg.ssh {
        Some(s) => { let (h, p, s2) = (cfg.host.clone(), cfg.port(), s.clone()); let t = tokio::task::spawn_blocking(move || super::tunnel::open(&s2, &h, p)).await.map_err(|e| e.to_string())??; ("127.0.0.1".to_string(), t.port, Some(t)) }
        None => (cfg.host.clone(), cfg.port(), None),
    };
    let db = Db::connect(&host, port, &cfg.user, &pass, &cfg.database).await?;
    let conn_id = db.id;
    let o = Arc::new(Open { db: AMutex::new(db), conn_id, tunnel: Mutex::new(tunnel), cfg: cfg.clone(), host, port, pass, tx: Mutex::new((false, 0)) });
    OPEN.lock().unwrap().get_or_insert_with(HashMap::new).insert(cfg.id.clone(), o.clone());
    Ok(o)
}
pub fn get(id: &str) -> Option<Arc<Open>> { OPEN.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()) }
pub async fn disconnect(id: &str) {
    let o = OPEN.lock().unwrap().as_mut().and_then(|m| m.remove(id));
    if let Some(o) = o { let mut d = o.db.lock().await; let _ = d.exec("ROLLBACK").await; o.tunnel.lock().unwrap().take(); }
    emit(DbUi::Tx { conn: id.to_string(), open: false, pending: 0 });
}

/// Run a statement you typed (console or table edit). Manual commit: changes join the open transaction; a schema change
/// commits on its own in MariaDB/MySQL, which is said first by the caller.
pub async fn run(o: &Arc<Open>, tab: &str, sql: &str, limit: usize) -> Result<Rows, String> {
    use super::safety::Kind;
    let st = super::safety::classify(sql);
    let manual = !o.cfg.auto_commit();
    let mut d = o.db.lock().await;
    if manual && st.kind == Kind::Write { let mut t = o.tx.lock().unwrap().clone(); if !t.0 { drop(t); d.exec("START TRANSACTION").await?; t = (true, 0); *o.tx.lock().unwrap() = t; } }
    let r = d.run(sql, limit, 0).await;
    drop(d);
    match st.kind {
        Kind::Write if manual && r.is_ok() => { let mut t = o.tx.lock().unwrap(); t.1 += 1; let (a, b) = *t; drop(t); emit(DbUi::Tx { conn: o.cfg.id.clone(), open: a, pending: b }); }
        Kind::Schema | Kind::Tx => { *o.tx.lock().unwrap() = (false, 0); emit(DbUi::Tx { conn: o.cfg.id.clone(), open: false, pending: 0 }); }
        _ => {}
    }
    let _ = tab;
    r
}
/// A change that may have to wait for Commit (`hold`): a transaction is opened for it when none is.
pub async fn run_held(o: &Arc<Open>, sql: &str, hold: bool) -> Result<Rows, String> {
    use super::safety::Kind;
    let st = super::safety::classify(sql);
    let mut d = o.db.lock().await;
    let open = o.tx.lock().unwrap().0;
    if (hold || open) && st.kind == Kind::Write && !open { d.exec("START TRANSACTION").await?; *o.tx.lock().unwrap() = (true, 0); }
    let r = d.run(sql, 50, 0).await;
    drop(d);
    if r.is_ok() { match st.kind { Kind::Write if o.tx.lock().unwrap().0 => { o.tx.lock().unwrap().1 += 1; } Kind::Schema => { *o.tx.lock().unwrap() = (false, 0); } _ => {} } }
    r
}
pub async fn commit(o: &Arc<Open>, keep: bool) -> Result<(), String> {
    let mut d = o.db.lock().await;
    d.exec(if keep { "COMMIT" } else { "ROLLBACK" }).await?;
    *o.tx.lock().unwrap() = (false, 0);
    emit(DbUi::Tx { conn: o.cfg.id.clone(), open: false, pending: 0 });
    Ok(())
}
/// Stop the running statement of this connection (from a second connection).
pub async fn cancel(o: &Arc<Open>) -> Result<(), String> { super::driver::cancel(&o.host, o.port, &o.cfg.user, &o.pass, o.conn_id).await }
