//! Open connections (with their SSH tunnels), shared by the panel, the consoles and Claude. Calls run on the network
//! runtime and answer through the window's queue (never waiting while drawing). Manual commit keeps a transaction open
//! per connection, with the number of changes waiting for Commit.
use super::config::DbConn;
use super::driver::{Canceller, Db, Describe, Rows, TableInfo};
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

pub struct Open { pub db: AMutex<Db>, pub canceller: Canceller, pub ddl_commits: bool, pub tunnel: Mutex<Option<Tunnel>>, pub via: Mutex<Option<crate::core::netvia::Forward>>, pub cfg: DbConn, pub host: String, pub port: u16, pub pass: String, pub tx: Mutex<(bool, u32)> }

static OPEN: Mutex<Option<HashMap<String, Arc<Open>>>> = Mutex::new(None);
static UI: Mutex<Option<Box<dyn Fn(DbUi) + Send>>> = Mutex::new(None);
pub fn set_ui(f: impl Fn(DbUi) + Send + 'static) { *UI.lock().unwrap() = Some(Box::new(f)); }
pub fn emit(ev: DbUi) { if let Some(f) = UI.lock().unwrap().as_ref() { f(ev) } }

pub fn is_open(id: &str) -> bool { OPEN.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(id)) }

/// Connect (through SSH when set), then the databases are listed.
pub async fn connect(cfg: DbConn, pass: String) -> Result<Arc<Open>, String> {
    if let Some(o) = OPEN.lock().unwrap().as_ref().and_then(|m| m.get(&cfg.key()).cloned()) { return Ok(o) }
    let (host, port, tunnel) = match &cfg.ssh {
        Some(s) => {
            // the SSH password or key passphrase (if one is saved) is handed to ssh by Tern itself, from the Keychain
            let askpass = super::keychain::get(&format!("{}#ssh", cfg.id)).map(|_| format!("{}#ssh", cfg.id));
            let (h, p, s2) = (cfg.host.clone(), cfg.port(), s.clone());
            // (0.10.0) SSH itself through one of your machines (a jump host), never through the machine opening it
            let ssh_via = (!cfg.via.is_empty() && crate::core::remote::my_id() != cfg.via).then(|| crate::core::netvia::NetVia { machine: cfg.via.clone(), name: cfg.via_name.clone(), ..Default::default() });
            let t = tokio::task::spawn_blocking(move || { let via = match &ssh_via { Some(v) => Some(crate::core::netvia::proxy_port(v).map_err(|e| e.replace("this project's network goes through it. It waits until it is back, or choose This computer in Project Settings", "this connection's SSH goes through it: wait, or edit the connection"))?), None => None }; super::tunnel::open_via(&s2, &h, p, askpass.as_deref(), via) }).await.map_err(|e| e.to_string())??;
            ("127.0.0.1".to_string(), t.port, Some(t)) }
        None => (cfg.host.clone(), cfg.port(), None),
    };
    // (0.9.9) chosen in the connection itself: Directly / Through SSH / Through <machine> (never a project-wide guess:
    // a database on this computer's localhost stays here)
    // (0.9.10) never through the machine that is opening it (a connection of that machine's project)
    let via = (cfg.ssh.is_none() && !cfg.via.is_empty() && crate::core::remote::my_id() != cfg.via).then(|| crate::core::netvia::NetVia { machine: cfg.via.clone(), name: cfg.via_name.clone(), ..Default::default() });
    // (0.10.0) said for a connection: its way is chosen in the connection, not in the project's network
    let conn_words = |e: String| e.replace("this project's network goes through it. It waits until it is back, or choose This computer in Project Settings", "this connection goes through it: wait, or edit the connection");
    let (host, port, fwd) = match via { Some(v) => { let f = crate::core::netvia::forward(&v, &host, port).await.map_err(conn_words)?; ("127.0.0.1".to_string(), f.port, Some(f)) } None => (host, port, None) };
    let db = Db::connect(&cfg, &host, port, &pass).await?;
    let (canceller, ddl_commits) = (db.canceller(), db.ddl_commits());
    let o = Arc::new(Open { db: AMutex::new(db), canceller, ddl_commits, tunnel: Mutex::new(tunnel), via: Mutex::new(fwd), cfg: cfg.clone(), host, port, pass, tx: Mutex::new((false, 0)) });
    OPEN.lock().unwrap().get_or_insert_with(HashMap::new).insert(cfg.key(), o.clone());
    Ok(o)
}
pub fn get(id: &str) -> Option<Arc<Open>> { OPEN.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()) }
pub async fn disconnect(id: &str) {
    let o = OPEN.lock().unwrap().as_mut().and_then(|m| m.remove(id));
    // only what is waiting is rolled back (nothing is sent when no transaction is open)
    if let Some(o) = o { if o.tx.lock().unwrap().0 { let mut d = o.db.lock().await; let _ = d.exec("ROLLBACK").await; } o.tunnel.lock().unwrap().take(); o.via.lock().unwrap().take(); }
    emit(DbUi::Tx { conn: id.to_string(), open: false, pending: 0 });
}

/// Run a statement you typed (console or table edit). Manual commit: changes join the open transaction; a schema change
/// commits on its own in MariaDB/MySQL, which is said first by the caller.
pub async fn run(o: &Arc<Open>, tab: &str, sql: &str, limit: usize) -> Result<Rows, String> {
    use super::safety::Kind;
    let st = super::safety::classify(sql);
    let manual = !o.cfg.auto_commit();
    let mut d = o.db.lock().await;
    // a change joins the transaction (PostgreSQL's schema changes too: they can be rolled back there)
    let joins = st.kind == Kind::Write || (st.kind == Kind::Schema && !o.ddl_commits);
    if manual && joins { let open = o.tx.lock().unwrap().0; if !open { d.begin().await?; *o.tx.lock().unwrap() = (true, 0); } }
    let r = d.run(sql, limit, 0).await;
    drop(d);
    match st.kind {
        _ if joins && manual && r.is_ok() => { let mut t = o.tx.lock().unwrap(); t.1 += 1; let (a, b) = *t; drop(t); emit(DbUi::Tx { conn: o.cfg.id.clone(), open: a, pending: b }); }
        Kind::Schema | Kind::Tx if r.is_ok() || st.kind == Kind::Tx => { *o.tx.lock().unwrap() = (false, 0); emit(DbUi::Tx { conn: o.cfg.id.clone(), open: false, pending: 0 }); }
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
    let joins = st.kind == Kind::Write || (st.kind == Kind::Schema && !o.ddl_commits);
    // MariaDB / MySQL / Oracle commit a schema change at once, and everything waiting with it: never behind the user's back
    if st.kind == Kind::Schema && o.ddl_commits && open {
        let n = o.tx.lock().unwrap().1;
        return Err(format!("Not run: on {} a schema change commits at once, and would also commit the {n} change{} waiting for the user's Commit. Ask the user to Commit or Roll back in Tern first (Databases).", o.cfg.engine.label(), if n == 1 { "" } else { "s" }))
    }
    if (hold || open) && joins && !open { d.begin().await?; *o.tx.lock().unwrap() = (true, 0); }
    let r = d.run(sql, 50, 0).await;
    drop(d);
    if r.is_ok() { match st.kind { _ if joins && o.tx.lock().unwrap().0 => { o.tx.lock().unwrap().1 += 1; } Kind::Schema => { *o.tx.lock().unwrap() = (false, 0); } _ => {} } }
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
pub async fn cancel(o: &Arc<Open>) -> Result<(), String> {
    match o.canceller.clone() {
        Canceller::My { conn_id } => super::driver::cancel(&o.host, o.port, &o.cfg.user, &o.pass, conn_id).await,
        Canceller::Pg(t) => t.cancel_query(super::pg::tls()).await.map_err(|e| e.to_string()),
        Canceller::Ora(c) => tokio::task::spawn_blocking(move || c.break_execution().map_err(super::ora::err)).await.map_err(|e| e.to_string())?,
    }
}
