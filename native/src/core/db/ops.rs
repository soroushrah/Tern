//! Every database action as one request, run on this Mac or (a remote project's connection) on the other Mac, with
//! the answer coming back to the window under a tag. The connection's settings travel with each request; its password
//! is read from the Keychain of the Mac that connects.
use super::config::DbConn;
use super::service;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum DbOp {
    Connect,
    Databases,
    Tables { db: String },
    Describe { db: String, table: String },
    /// (0.14.0) the database's own functions and procedures (completion)
    Routines { db: String },
    /// (0.14.0) a record changed in the grid (types without SQL); in manual commit it waits for Commit
    Change { db: String, table: String, change: super::driver::Change },
    /// (0.14.0) a similarity search (vector databases)
    Search { db: String, table: String, search: super::driver::Search },
    Page { db: String, table: String, filter: String, order: Option<(String, bool)>, offset: u64, limit: usize },
    Count { db: String, table: String, filter: String },
    /// a statement you run (console, table edits); manual commit keeps it in a transaction
    Run { sql: String, limit: usize },
    /// Claude's change: on staging and prod (and manual commit) it waits in a transaction for your Commit
    ClaudeRun { sql: String },
    /// Claude's read: read-only, capped
    Read { sql: String, limit: usize },
    Explain { sql: String },
    RowsTouched { sql: String },
    Commit { keep: bool },
    /// the SSH password (or key passphrase), kept in the Keychain of the Mac that connects
    SetSshPassword { password: String },
    /// what waits for Commit on this connection
    TxState,
    Cancel,
    Disconnect,
    SetPassword { password: String },
    /// (0.14.0) a vector database's embedding key ("<id>#embed" in the Keychain of the machine that connects)
    SetEmbedKey { key: String },
}

fn tx_of(o: &service::Open) -> Value { let (open, pending) = *o.tx.lock().unwrap(); json!({"open": open, "pending": pending}) }

/// Run a request here.
pub async fn exec(cfg: DbConn, op: DbOp) -> Result<Value, String> {
    if let DbOp::SetPassword { password } = &op { super::keychain::set(&cfg.id, password)?; return Ok(json!(true)) }
    if let DbOp::SetEmbedKey { key } = &op { if key.is_empty() { super::keychain::remove(&format!("{}#embed", cfg.id)); } else { super::keychain::set(&format!("{}#embed", cfg.id), key)?; } return Ok(json!(true)) }
    if let DbOp::SetSshPassword { password } = &op { super::keychain::set(&format!("{}#ssh", cfg.id), password)?; return Ok(json!(true)) }
    if let DbOp::Disconnect = op { service::disconnect(&cfg.key()).await; service::disconnect(&format!("{}#read", cfg.key())).await; return Ok(json!(true)) }
    // (0.15.0) a type that needs something on this machine first (DuckDB's engine, Oracle's client): until it is set
    // up, Connect answers how far it is (the connection shows it, and asks again); a failure is its error
    if let DbOp::Connect = op { if let Some(s) = super::setup::progress(cfg.engine)? { return Ok(json!({"setup": s})) } }
    // Claude's reads use a session of their own: they never touch a transaction of yours (in MariaDB a read-only
    // transaction would otherwise commit the changes you have waiting)
    let cfg = if matches!(op, DbOp::Read { .. }) { let mut c = cfg; c.session = Some(format!("{}#read", c.key())); c } else { cfg };
    // (0.18.1) a statement never runs where its connection was before it was edited; Commit, Stop and what waits are about
    // the session that is open
    let open = matches!(op, DbOp::Commit { .. } | DbOp::Cancel | DbOp::TxState);
    let o = match service::get(&cfg.key()) {
        Some(o) if open || service::good_for(&o, &cfg) => o,
        _ => { let pass = super::keychain::get(&cfg.id).unwrap_or_default(); service::connect(cfg.clone(), pass).await? }
    };
    Ok(match op {
        DbOp::Connect | DbOp::Databases => json!({"databases": o.db.lock().await.databases().await?}),
        DbOp::Tables { db } => json!(o.db.lock().await.tables(&db).await?),
        DbOp::Describe { db, table } => json!(o.db.lock().await.describe(&db, &table).await?),
        DbOp::Routines { db } => json!(o.db.lock().await.routines(&db).await?),
        DbOp::Change { db, table, change } => { let r = service::change(&o, &db, &table, &change, !o.cfg.auto_commit()).await?; json!({"rows": r, "tx": tx_of(&o)}) }
        DbOp::Search { db, table, search } => json!(o.db.lock().await.search(&db, &table, &search).await?),
        DbOp::Page { db, table, filter, order, offset, limit } => json!(o.db.lock().await.page(&db, &table, &filter, order.as_ref().map(|(c, d)| (c.as_str(), *d)), offset, limit).await?),
        DbOp::Count { db, table, filter } => json!(o.db.lock().await.count(&db, &table, &filter).await?),
        DbOp::Run { sql, limit } => { let r = service::run(&o, "", &sql, limit).await?; json!({"rows": r, "tx": tx_of(&o)}) }
        DbOp::ClaudeRun { sql } => { let r = service::run_held(&o, &sql, !o.cfg.claude_commits_itself()).await?; json!({"rows": r, "tx": tx_of(&o)}) }
        DbOp::TxState => json!({"tx": tx_of(&o)}),
        DbOp::Read { sql, limit } => json!(o.db.lock().await.read(&sql, limit, 30).await?),
        DbOp::Explain { sql } => json!(o.db.lock().await.explain(&sql).await?),
        DbOp::RowsTouched { sql } => json!(o.db.lock().await.rows_touched(&sql).await),
        DbOp::Commit { keep } => { service::commit(&o, keep).await?; json!({"tx": tx_of(&o)}) }
        DbOp::Cancel => { service::cancel(&o).await?; json!(true) }
        DbOp::Disconnect | DbOp::SetPassword { .. } | DbOp::SetSshPassword { .. } | DbOp::SetEmbedKey { .. } => unreachable!(),
    })
}

/// A request to a database that another machine opens. (0.18.2) An older Tern there would install what the type needs by
/// itself: the person is asked here first.
pub fn call_there(root: &str, cfg: &DbConn, op: &DbOp) -> Result<Value, String> {
    if let Some(id) = super::setup::needs(cfg.engine).filter(|_| !matches!(op, DbOp::Disconnect | DbOp::SetPassword { .. } | DbOp::SetSshPassword { .. } | DbOp::SetEmbedKey { .. })) { crate::core::installs::gate(root, id)?; }
    crate::core::remote::call(root, "db", json!({"cfg": cfg, "req": op}))
}
/// Where a connection opens: here, or on the other Mac (a remote project's, unless set to this Mac).
pub fn runs_remote(root: &str, cfg: &DbConn) -> bool { crate::core::remote::is_remote(root) && !cfg.from_here }

/// Ask in the background; the answer comes to the window as RemoteUi::Db { tag, r }.
#[cfg(test)] thread_local! { /** the sessions let go: (the project's folder, the session) */ pub static LET_GO: std::cell::RefCell<Vec<(String, String)>> = const { std::cell::RefCell::new(vec![]) }; }
pub fn request(tag: String, root: String, cfg: DbConn, op: DbOp) {
    #[cfg(test)] if let DbOp::Disconnect = op { LET_GO.with(|v| v.borrow_mut().push((root.clone(), cfg.key()))); }
    let remote = runs_remote(&root, &cfg);
    let rt = crate::core::remote::rt();
    if remote {
        std::thread::spawn(move || {
            let r = call_there(&root, &cfg, &op);
            crate::core::remote::emit_db(tag, r);
        });
    } else {
        // a request that fails unexpectedly still answers (no tab left waiting)
        rt.spawn(async move { let r = match tokio::spawn(exec(cfg, op)).await { Ok(r) => r, Err(_) => Err("Something went wrong reading the answer of the database (please report it)".into()) }; crate::core::remote::emit_db(tag, r); });
    }
}

/// The other Mac runs a guest's request (Op::Call "db").
pub fn host_call(args: &Value) -> Result<Value, String> {
    let cfg: DbConn = serde_json::from_value(args["cfg"].clone()).map_err(|e| e.to_string())?;
    let op: DbOp = serde_json::from_value(args["req"].clone()).map_err(|e| e.to_string())?;
    let h = tokio::runtime::Handle::current();
    h.block_on(async move { tokio::spawn(exec(cfg, op)).await.unwrap_or_else(|_| Err("Something went wrong reading the answer of the database".into())) })
}
