//! Open connections (with their SSH tunnels), shared by the panel, the consoles and Claude. Calls run on the network
//! runtime and answer through the window's queue (never waiting while drawing). Manual commit keeps a transaction open
//! per connection, with the number of changes waiting for Commit.
use super::config::DbConn;
use super::driver::{Canceller, Db, Rows};
use super::tunnel::Tunnel;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::Mutex as AMutex;

pub struct Open { pub db: AMutex<Db>, pub canceller: Canceller, pub ddl_commits: bool, pub tunnel: Mutex<Option<Tunnel>>, pub via: Mutex<Option<crate::core::netvia::Forward>>, pub cfg: DbConn, pub host: String, pub port: u16, pub pass: String, pub tx: Mutex<(bool, u32)>,
    /// (0.14.0) the database keeps changes in a transaction of its own; else they wait here (`held`) and run at Commit
    pub transactional: bool,
    pub held: Mutex<Vec<Held>> }
/// (0.14.0) A change waiting for Commit in Tern (a database without transactions: Redis, MongoDB, InfluxDB, vectors).
#[derive(Clone, Debug)]
pub enum Held { /** the statement and the database it was written for */ Stmt(String, Option<String>), Change { db: String, table: String, change: super::driver::Change } }
fn held_rows(n: usize, what: &str) -> Rows { Rows { note: format!("Waits for Commit: this database has no transactions, so Tern runs {what} when you Commit ({n} waiting)."), ..Default::default() } }

static OPEN: Mutex<Option<HashMap<String, Arc<Open>>>> = Mutex::new(None);


/// (0.18.1) The open session is right for `cfg`. Not when the connection was changed since (another machine, another
/// server): it is opened again. Changes not committed yet end first, where they were made (a transaction with none in it
/// is no reason to stay).
pub fn good_for(o: &Open, cfg: &DbConn) -> bool { o.tx.lock().unwrap().1 > 0 || !o.held.lock().unwrap().is_empty() || o.cfg.same_place(cfg) }
/// Connect (through SSH when set), then the databases are listed.
pub async fn connect(cfg: DbConn, pass: String) -> Result<Arc<Open>, String> {
    let open = get(&cfg.key());
    if let Some(o) = open { if good_for(&o, &cfg) { return Ok(o) } disconnect(&cfg.key()).await; }
    // (0.14.0) where it is reached: a file needs no network; an address (URL) is reached at its host and port
    use super::config::Form;
    let file = cfg.engine.form() == Form::File;
    // (Pinecone with no address: its cloud)
    let addr = if cfg.host.trim().is_empty() && cfg.engine == super::config::Engine::Pinecone { "https://api.pinecone.io".to_string() } else { cfg.host.clone() };
    // a server given as a connection string (mongodb://…, redis://…): SSH or a machine reach its first host and port;
    // without them the driver gets the whole string
    let url = !file && cfg.engine.form() == Form::Server && cfg.host.contains("://");
    let (thost, tport) = match cfg.engine.form() { Form::Address => { let (_, h, p, _) = super::web::parse(&addr, cfg.engine.default_port())?; (h, p) } _ if url => conn_string_host(&cfg.host, cfg.port()), _ => (cfg.host.clone(), cfg.port()) };
    let (host, port, tunnel) = match cfg.ssh.as_ref().filter(|_| !file) {
        Some(s) => {
            // the SSH password or key passphrase (if one is saved) is handed to ssh by Tern itself, from the Keychain
            let askpass = super::keychain::get(&format!("{}#ssh", cfg.id)).map(|_| format!("{}#ssh", cfg.id));
            let (h, p, s2) = (thost.clone(), tport, s.clone());
            // (0.10.0) SSH itself through one of your machines (a jump host), never through the machine opening it
            let ssh_via = (!cfg.via.is_empty() && crate::core::remote::my_id() != cfg.via).then(|| crate::core::netvia::NetVia { machine: cfg.via.clone(), name: cfg.via_name.clone(), ..Default::default() });
            let t = tokio::task::spawn_blocking(move || { let via = match &ssh_via { Some(v) => Some(crate::core::netvia::proxy_port(v).map_err(|e| e.replace("this project's network goes through it. It waits until it is back, or choose This device in Project Settings", "this connection's SSH goes through it: wait, or edit the connection"))?), None => None }; super::tunnel::open_via(&s2, &h, p, askpass.as_deref(), via) }).await.map_err(|e| e.to_string())??;
            ("127.0.0.1".to_string(), t.port, Some(t)) }
        None => (if url { cfg.host.clone() } else { thost.clone() }, tport, None),
    };
    // (0.9.9) chosen in the connection itself: Directly / Through SSH / Through <machine> (never a project-wide guess:
    // a database on this computer's localhost stays here)
    // (0.9.10) never through the machine that is opening it (a connection of that machine's project)
    let via = (!file && cfg.ssh.is_none() && !cfg.via.is_empty() && crate::core::remote::my_id() != cfg.via).then(|| crate::core::netvia::NetVia { machine: cfg.via.clone(), name: cfg.via_name.clone(), ..Default::default() });
    // (0.10.0) said for a connection: its way is chosen in the connection, not in the project's network
    let conn_words = |e: String| e.replace("this project's network goes through it. It waits until it is back, or choose This device in Project Settings", "this connection goes through it: wait, or edit the connection");
    let (host, port, fwd) = match via { Some(v) => { let f = crate::core::netvia::forward(&v, &thost, tport).await.map_err(conn_words)?; ("127.0.0.1".to_string(), f.port, Some(f)) } None => (host, port, None) };
    let db = Db::connect(&cfg, &host, port, &pass).await?;
    let (canceller, ddl_commits, transactional) = (db.canceller(), db.ddl_commits(), db.transactional());
    let o = Arc::new(Open { db: AMutex::new(db), canceller, ddl_commits, tunnel: Mutex::new(tunnel), via: Mutex::new(fwd), cfg: cfg.clone(), host, port, pass, tx: Mutex::new((false, 0)), transactional, held: Mutex::new(vec![]) });
    OPEN.lock().unwrap().get_or_insert_with(HashMap::new).insert(cfg.key(), o.clone());
    Ok(o)
}
/// (0.14.0) The first host and port of a redis:// or mongodb:// string (user, password, path and options left out).
pub fn conn_string_host(s: &str, default_port: u16) -> (String, u16) {
    let rest = s.split_once("://").map(|x| x.1).unwrap_or(s);
    let rest = rest.split(['/', '?']).next().unwrap_or("");
    let rest = rest.rsplit_once('@').map(|x| x.1).unwrap_or(rest);
    let first = rest.split(',').next().unwrap_or("");
    match first.rsplit_once(':') { Some((h, p)) if !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()) => (h.trim_matches(['[', ']']).to_string(), p.parse().unwrap_or(default_port)), _ => (first.trim_matches(['[', ']']).to_string(), default_port) }
}
#[cfg(test)]
#[test]
fn connection_strings_give_their_first_host() {
    assert_eq!(conn_string_host("mongodb://u:p@db1.x:27018,db2.x:27019/app?replicaSet=rs", 27017), ("db1.x".into(), 27018));
    assert_eq!(conn_string_host("rediss://:pw@cache.x", 6379), ("cache.x".into(), 6379));
    assert_eq!(conn_string_host("redis://[::1]:6380/2", 6379), ("::1".into(), 6380));
}
pub fn get(id: &str) -> Option<Arc<Open>> { OPEN.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()) }
pub async fn disconnect(id: &str) {
    let o = OPEN.lock().unwrap().as_mut().and_then(|m| m.remove(id));
    // only what is waiting is rolled back (nothing is sent when no transaction is open)
    if let Some(o) = o { if o.tx.lock().unwrap().0 && o.transactional { let mut d = o.db.lock().await; let _ = d.end(false).await; } o.held.lock().unwrap().clear(); }
    // (its tunnel ends with the session itself: a statement still running in it keeps both until it is done)
}

/// The transaction opened for a statement that failed or was stopped, with nothing else in it: it ends (it would keep its
/// locks, and the session, for nothing).
async fn undo(o: &Open, d: &mut Db) { if d.end(false).await.is_ok() { *o.tx.lock().unwrap() = (false, 0); } }
/// Run a statement you typed (console or table edit). Manual commit: changes join the open transaction; a schema change
/// commits on its own in MariaDB/MySQL, which is said first by the caller.
pub async fn run(o: &Arc<Open>, tab: &str, sql: &str, limit: usize) -> Result<Rows, String> {
    use super::safety::Kind;
    let mut d = o.db.lock().await;
    let st = d.classify(sql);
    let manual = !o.cfg.auto_commit();
    // (0.14.0) no transactions in this database: a change waits here for Commit
    if manual && !o.transactional && matches!(st.kind, Kind::Write | Kind::Schema) {
        // (pushed while the session is held: a Commit running meanwhile never loses it)
        let n = { let mut h = o.held.lock().unwrap(); h.push(Held::Stmt(sql.to_string(), d.current_db())); h.len() };
        *o.tx.lock().unwrap() = (true, n as u32);
        drop(d);
        let _ = tab; return Ok(held_rows(n, "it"))
    }
    // a change joins the transaction (PostgreSQL's schema changes too: they can be rolled back there)
    let joins = st.kind == Kind::Write || (st.kind == Kind::Schema && !o.ddl_commits);
    let begun = manual && joins && !o.tx.lock().unwrap().0;
    if begun { d.begin().await?; *o.tx.lock().unwrap() = (true, 0); }
    let r = d.run(sql, limit, 0).await;
    if begun && r.is_err() { undo(o, &mut d).await; }
    drop(d);
    match st.kind {
        _ if joins && manual && r.is_ok() => { o.tx.lock().unwrap().1 += 1; }
        Kind::Schema | Kind::Tx if r.is_ok() || st.kind == Kind::Tx => { *o.tx.lock().unwrap() = (false, 0); }
        _ => {}
    }
    let _ = tab;
    r
}
/// A change that may have to wait for Commit (`hold`): a transaction is opened for it when none is.
pub async fn run_held(o: &Arc<Open>, sql: &str, hold: bool) -> Result<Rows, String> {
    use super::safety::Kind;
    let mut d = o.db.lock().await;
    let st = d.classify(sql);
    let open = o.tx.lock().unwrap().0;
    // (0.14.0) no transactions in this database: held here, run at the user's Commit
    if (hold || open) && !o.transactional && matches!(st.kind, Kind::Write | Kind::Schema) {
        let n = { let mut h = o.held.lock().unwrap(); h.push(Held::Stmt(sql.to_string(), d.current_db())); h.len() };
        *o.tx.lock().unwrap() = (true, n as u32);
        drop(d);
        return Ok(held_rows(n, "it"))
    }
    let joins = st.kind == Kind::Write || (st.kind == Kind::Schema && !o.ddl_commits);
    // MariaDB / MySQL / Oracle commit a schema change at once, and everything waiting with it: never behind the user's back
    if st.kind == Kind::Schema && o.ddl_commits && open {
        let n = o.tx.lock().unwrap().1;
        return Err(format!("Not run: on {} a schema change commits at once, and would also commit the {n} change{} waiting for the user's Commit. Ask the user to Commit or Roll back in Tern first (Databases).", o.cfg.engine.label(), if n == 1 { "" } else { "s" }))
    }
    let begun = hold && joins && !open;
    if begun { d.begin().await?; *o.tx.lock().unwrap() = (true, 0); }
    let r = d.run(sql, 50, 0).await;
    if begun && r.is_err() { undo(o, &mut d).await; }
    drop(d);
    if r.is_ok() { match st.kind { _ if joins && o.tx.lock().unwrap().0 => { o.tx.lock().unwrap().1 += 1; } Kind::Schema => { *o.tx.lock().unwrap() = (false, 0); } _ => {} } }
    r
}
pub async fn commit(o: &Arc<Open>, keep: bool) -> Result<(), String> {
    let mut d = o.db.lock().await;
    if !o.transactional {
        // (0.14.0) what waits in Tern runs now, in order; the first that fails stops (it and the rest stay waiting)
        let list = o.held.lock().unwrap().clone();
        let mut done = 0usize;
        if keep {
            for h in &list {
                let r = match h {
                    // in the database it was written for (the session's current one put back after)
                    Held::Stmt(s, db) => { let was = d.current_db(); if let Some(db) = db { d.set_current_db(db); } let r = d.run(s, 50, 0).await.map(|_| ()); if let Some(w) = was { d.set_current_db(&w); } r }
                    Held::Change { db, table, change } => d.change(db, table, change).await.map(|_| ()) };
                if let Err(e) = r { let rest: Vec<Held> = list[done..].to_vec(); let n = rest.len(); *o.held.lock().unwrap() = rest; *o.tx.lock().unwrap() = (true, n as u32); return Err(format!("{done} of {} ran; this one failed and waits with the rest: {e}", list.len())) }
                done += 1;
            }
        }
        o.held.lock().unwrap().clear();
        *o.tx.lock().unwrap() = (false, 0);
        return Ok(())
    }
    d.end(keep).await?;
    *o.tx.lock().unwrap() = (false, 0);
    Ok(())
}
/// (0.14.0) A record changed (the grid, Claude) on a database without SQL: held for Commit when `hold` or something
/// already waits, else run now.
pub async fn change(o: &Arc<Open>, db: &str, table: &str, c: &super::driver::Change, hold: bool) -> Result<Rows, String> {
    // the session held first: a Commit running meanwhile never loses this change (review 0.14.0)
    let mut d = o.db.lock().await;
    let open = o.tx.lock().unwrap().0;
    if hold || open {
        let n = { let mut h = o.held.lock().unwrap(); h.push(Held::Change { db: db.into(), table: table.into(), change: c.clone() }); h.len() };
        *o.tx.lock().unwrap() = (true, n as u32);
        return Ok(held_rows(n, "this change"))
    }
    let n = d.change(db, table, c).await?;
    Ok(Rows { affected: n, ..Default::default() })
}
/// Stop the running statement of this connection (from a second connection).
pub async fn cancel(o: &Arc<Open>) -> Result<(), String> {
    match o.canceller.clone() {
        Canceller::My { conn_id } => super::driver::cancel(&o.host, o.port, &o.cfg.user, &o.pass, conn_id).await,
        Canceller::Pg(t) => t.cancel_query(super::pg::tls()).await.map_err(|e| e.to_string()),
        Canceller::Ora(c) => tokio::task::spawn_blocking(move || c.break_execution().map_err(super::ora::err)).await.map_err(|e| e.to_string())?,
        Canceller::Own(f) => { f(); Ok(()) }
        Canceller::None => Err("This database's requests cannot be stopped from outside: it ends by itself (reads have a 30 s limit)".into()),
    }
}

/// (0.18.1) An open session never outlives a change of its connection (another file, server, user or machine); a name or
/// a colour changed keeps it, and so do changes that wait for Commit (they end where they were made).
#[cfg(test)]
#[tokio::test]
async fn a_changed_connection_is_opened_again() {
    let d = std::env::temp_dir().join(format!("tern-db-again-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
    let cfg = |f: &str, name: &str| DbConn { engine: super::config::Engine::Sqlite, ..serde_json::from_value(serde_json::json!({ "id": "again", "name": name, "host": "", "file": d.join(f).to_string_lossy() })).unwrap() };
    let a = connect(cfg("a.db", "A"), String::new()).await.unwrap();
    assert!(Arc::ptr_eq(&a, &connect(cfg("a.db", "Renamed"), String::new()).await.unwrap()), "the same place: kept");
    let b = connect(cfg("b.db", "A"), String::new()).await.unwrap(); assert!(!Arc::ptr_eq(&a, &b) && b.cfg.file.ends_with("b.db"));
    *b.tx.lock().unwrap() = (true, 1);
    assert!(Arc::ptr_eq(&b, &connect(cfg("a.db", "A"), String::new()).await.unwrap()), "waiting changes are not thrown away");
    *b.tx.lock().unwrap() = (false, 0); disconnect("again").await; let _ = std::fs::remove_dir_all(&d);
}
/// (0.18.1) So does a console that is open already: its next statement runs where the connection is now, not where it was
/// (another file, another commit mode). Commit ends the changes where they were made, and a statement that runs is left to
/// end where it began.
#[cfg(test)]
#[tokio::test]
async fn an_open_console_follows_its_connection() {
    use super::ops::{exec, DbOp}; use serde_json::json;
    let d = std::env::temp_dir().join(format!("tern-db-follow-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
    let cfg = |f: &str, auto: bool| DbConn { engine: super::config::Engine::Sqlite, session: Some("follow#tab".into()), auto_commit: Some(auto), ..serde_json::from_value(json!({ "id": "follow", "name": "F", "host": "", "file": d.join(f).to_string_lossy() })).unwrap() };
    let run = |c: DbConn, sql: &str| { let sql = sql.to_string(); async move { exec(c, DbOp::Run { sql, limit: 10 }).await } }; let who = |v: serde_json::Value| v["rows"]["rows"][0][0].as_str().unwrap_or("").to_string();
    for f in ["a.db", "b.db"] { run(cfg(f, true), "create table t(who text)").await.unwrap(); run(cfg(f, true), &format!("insert into t values ('{f}')")).await.unwrap(); }
    assert_eq!(who(run(cfg("a.db", true), "select who from t").await.unwrap()), "a.db"); assert_eq!(who(run(cfg("b.db", true), "select who from t").await.unwrap()), "b.db");
    // a statement running when the connection changes: its session (and its tunnel) stays until it is done
    let old = get("follow#tab").unwrap(); let weak = Arc::downgrade(&old); let busy = old.db.lock().await;
    assert_eq!(who(run(cfg("a.db", true), "select who from t").await.unwrap()), "a.db"); drop(busy); assert!(weak.upgrade().is_some()); drop(old); assert!(weak.upgrade().is_none(), "then it ends");
    // a change that failed leaves nothing open: the next statement runs where the connection is now
    assert!(run(cfg("a.db", false), "insert into nowhere values (1)").await.is_err()); assert_eq!(*get("follow#tab").unwrap().tx.lock().unwrap(), (false, 0));
    get("follow#tab").unwrap().tx.lock().unwrap().0 = true; // (nor does an open transaction with nothing in it)
    assert_eq!(who(run(cfg("b.db", false), "select who from t").await.unwrap()), "b.db"); assert_eq!(who(run(cfg("a.db", true), "select who from t").await.unwrap()), "a.db");
    // changes that wait: Commit is theirs, with the connection's new settings too
    run(cfg("a.db", false), "update t set who = 'changed'").await.unwrap(); let tx = exec(cfg("b.db", false), DbOp::TxState).await.unwrap(); assert_eq!((tx["tx"]["open"].clone(), tx["tx"]["pending"].clone()), (json!(true), json!(1)));
    exec(cfg("b.db", false), DbOp::Commit { keep: true }).await.unwrap(); assert_eq!(who(run(cfg("b.db", false), "select who from t").await.unwrap()), "b.db"); assert_eq!(who(run(cfg("a.db", true), "select who from t").await.unwrap()), "changed");
    disconnect("follow#tab").await; let _ = std::fs::remove_dir_all(&d);
}
