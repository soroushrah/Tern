//! Against a real MariaDB (and an SSH server in front of it), when TERN_DB_TEST=1:
//!   docker run -d --name tern-dbtest -e MARIADB_ROOT_PASSWORD=tern-test-pw -e MARIADB_DATABASE=shop -p 127.0.0.1:33099:3306 mariadb:12.3
//!   (seeded with customers, products, orders; see the release notes of 0.2.0) and TERN_DB_TEST_SSH_KEY for the SSH tests.
#![cfg(test)]
use super::config::{DbConn, Engine, Env};
use super::service;

fn on() -> bool { std::env::var("TERN_DB_TEST").is_ok() }
fn conn(id: &str, env: Env) -> DbConn {
    serde_json::from_value(serde_json::json!({"id": id, "name": "shop", "engine": "mariadb", "host": "127.0.0.1", "port": 33099, "user": "root", "database": "shop", "env": match env { Env::Prod => "prod", Env::Staging => "staging", Env::Dev => "dev", Env::Local => "local" }})).unwrap()
}
fn rt() -> &'static tokio::runtime::Runtime { crate::core::remote::rt() }

#[test]
#[ignore]
fn db_browse_page_and_read_only() {
    if !on() { return }
    rt().block_on(async {
        let o = service::connect(conn("t-browse", Env::Local), "tern-test-pw".into()).await.unwrap();
        let mut d = o.db.lock().await;
        assert!(d.databases().await.unwrap().contains(&"shop".to_string()));
        let t = d.tables("shop").await.unwrap();
        assert!(t.iter().any(|x| x.name == "paid_orders" && x.kind == "view"));
        // a view: its definition answers with other columns (this used to panic)
        let dv = d.describe("shop", "paid_orders").await.unwrap();
        assert!(dv.ddl.contains("VIEW") && !dv.columns.is_empty(), "{dv:?}");
        let ds = d.describe("shop", "orders").await.unwrap();
        assert!(ds.fks.iter().any(|f| f.table == "customers"), "foreign keys: {:?}", ds.fks);
        let p = d.page("shop", "orders", "status = 'paid'", Some(("id", false)), 100, 50).await.unwrap();
        assert_eq!(p.rows.len(), 50); assert!(p.more);
        assert!(d.read("DELETE FROM orders", 10, 5).await.is_err(), "Claude's reads never change anything");
        drop(d); service::disconnect("t-browse").await;
    });
}

#[test]
#[ignore]
fn db_manual_commit_and_the_schema_change_commit() {
    if !on() { return }
    rt().block_on(async {
        let o = service::connect(conn("t-tx", Env::Staging), "tern-test-pw".into()).await.unwrap();
        assert!(!o.cfg.auto_commit(), "staging: manual commit");
        service::run(&o, "c1", "UPDATE customers SET banned = 1 WHERE id = 3", 10).await.unwrap();
        assert_eq!(*o.tx.lock().unwrap(), (true, 1), "a change waits for Commit");
        service::commit(&o, false).await.unwrap();
        let mut d = o.db.lock().await;
        let b: Option<i64> = { use mysql_async::prelude::*; let super::driver::Db::My(m) = &mut *d else { panic!("mariadb") }; m.conn.query_first("SELECT banned FROM customers WHERE id = 3").await.unwrap() };
        assert_eq!(b, Some(0), "rolled back");
        drop(d); service::disconnect("t-tx").await;
    });
}

#[test]
#[ignore]
fn db_through_ssh() {
    if !on() { return }
    let Ok(key) = std::env::var("TERN_DB_TEST_SSH_KEY") else { return };
    rt().block_on(async {
        let mut c = conn("t-ssh", Env::Dev); c.host = "tern-dbtest".into(); c.port = 3306;
        c.ssh = Some(super::tunnel::Ssh { host: "127.0.0.1".into(), user: "root".into(), port: 22299, key });
        let o = service::connect(c, "tern-test-pw".into()).await.unwrap();
        let n = o.db.lock().await.count("shop", "orders", "").await.unwrap();
        assert!(n >= 50000);
        service::disconnect("t-ssh").await;
    });
}

#[test]
fn defaults_follow_the_environment() {
    let mut c = conn("x", Env::Local);
    assert!(c.auto_commit() && c.claude_commits_itself());
    c.env = Env::Prod; assert!(!c.auto_commit() && !c.claude_commits_itself());
    c.auto_commit = Some(true); assert!(c.auto_commit() && !c.claude_commits_itself(), "on prod Claude's writes always wait for your Commit");
    assert_eq!(c.engine, Engine::Mariadb); assert_eq!(c.port(), 33099);
    assert!(!c.allow.read && c.allow.schema, "Claude sees the schema; data reading is opt-in");
}

/// Two consoles on one connection are two sessions: a change waiting in one is not seen by the other, and rolling it
/// back touches only its own (like DBeaver's editor per connection).
#[test]
#[ignore]
fn db_two_consoles_have_their_own_sessions() {
    if std::env::var("TERN_DB_TEST").is_err() { return }
    rt().block_on(async {
        let mut a = conn("consoles-test", Env::Staging); a.session = Some("consoles-test#a".into());
        let mut b = conn("consoles-test", Env::Staging); b.session = Some("consoles-test#b".into());
        let oa = super::service::connect(a.clone(), "tern-test-pw".into()).await.unwrap();
        let ob = super::service::connect(b.clone(), "tern-test-pw".into()).await.unwrap();
        let id = |c: &super::driver::Canceller| match c { super::driver::Canceller::My { conn_id } => *conn_id, _ => 0 };
        assert_ne!(id(&oa.canceller), id(&ob.canceller), "two server sessions");
        super::service::run(&oa, "", "UPDATE customers SET banned = 1 WHERE id = 11", 5).await.unwrap();
        assert_eq!(oa.tx.lock().unwrap().1, 1, "waits in console a");
        assert_eq!(ob.tx.lock().unwrap().1, 0, "console b has nothing waiting");
        let seen = super::service::run(&ob, "", "SELECT banned FROM customers WHERE id = 11", 5).await.unwrap();
        assert_eq!(seen.rows[0][0].as_deref(), Some("0"), "b does not see a's change before Commit");
        super::service::commit(&oa, false).await.unwrap();
        super::service::disconnect(&a.key()).await; super::service::disconnect(&b.key()).await;
    });
}

/// Claude's reads use their own session: on MariaDB a read-only transaction would otherwise commit what you have waiting.
#[test]
#[ignore]
fn db_claudes_read_never_commits_your_waiting_changes() {
    if !on() { return }
    rt().block_on(async {
        let mut c = conn("t-readsess", Env::Staging); c.allow.read = true;
        crate::core::db::keychain::set("t-readsess", "tern-test-pw").unwrap();
        let v = super::ops::exec(c.clone(), super::ops::DbOp::Run { sql: "UPDATE customers SET banned = 1 WHERE id = 21".into(), limit: 5 }).await.unwrap();
        assert_eq!(v["tx"]["pending"], 1, "waits for Commit");
        let r = super::ops::exec(c.clone(), super::ops::DbOp::Read { sql: "SELECT banned FROM customers WHERE id = 21".into(), limit: 5 }).await.unwrap();
        assert_eq!(r["rows"][0][0], "0", "Claude reads what is committed");
        let t = super::ops::exec(c.clone(), super::ops::DbOp::TxState).await.unwrap();
        assert_eq!(t["tx"]["pending"], 1, "your change still waits (not committed by Claude's read)");
        super::ops::exec(c.clone(), super::ops::DbOp::Commit { keep: false }).await.unwrap();
        super::ops::exec(c, super::ops::DbOp::Disconnect).await.unwrap();
        crate::core::db::keychain::remove("t-readsess");
    });
}

fn pg_on() -> bool { std::env::var("TERN_PG_TEST").is_ok() }
fn pg(id: &str, env: Env) -> DbConn { serde_json::from_value(serde_json::json!({"id": id, "name": "shop pg", "engine": "postgres", "host": "127.0.0.1", "port": 35432, "user": "postgres", "database": "shop", "env": match env { Env::Prod => "prod", Env::Staging => "staging", Env::Dev => "dev", Env::Local => "local" }})).unwrap() }

/// PostgreSQL (TERN_PG_TEST=1, the test container on 35432): browse, page, read-only, schema changes roll back,
/// an error inside a transaction keeps what waits, Stop.
#[test]
#[ignore]
fn pg_browse_commit_and_the_savepoint_guard() {
    if !pg_on() { return }
    rt().block_on(async {
        let o = service::connect(pg("t-pg", Env::Staging), "tern-test-pw".into()).await.unwrap();
        {
            let mut d = o.db.lock().await;
            let schemas = d.databases().await.unwrap();
            assert_eq!(schemas.first().map(String::as_str), Some("public"), "{schemas:?}");
            assert!(schemas.contains(&"reporting".to_string()));
            let t = d.tables("public").await.unwrap();
            assert!(t.iter().any(|x| x.name == "paid_orders" && x.kind == "view") && t.iter().any(|x| x.name == "orders" && x.kind == "table"), "{t:?}");
            let ds = d.describe("public", "orders").await.unwrap();
            assert!(ds.columns.iter().any(|c| c.name == "id" && c.key == "PRI" && c.extra == "serial"), "{:?}", ds.columns);
            assert!(ds.columns.iter().any(|c| c.name == "tags" && c.ty == "text[]"));
            assert!(ds.fks.iter().any(|f| f.table == "customers" && f.columns == vec!["customer_id".to_string()]), "{:?}", ds.fks);
            assert!(ds.indexes.iter().any(|i| i.name == "idx_cust"));
            assert!(ds.ddl.starts_with("CREATE TABLE \"public\".\"orders\"") && ds.ddl.contains("FOREIGN KEY"), "{}", ds.ddl);
            let v = d.describe("public", "paid_orders").await.unwrap();
            assert!(v.ddl.starts_with("CREATE VIEW"), "{}", v.ddl);
            let p = d.page("public", "orders", "status = 'paid'", Some(("id", true)), 0, 100).await.unwrap();
            assert_eq!((p.rows.len(), p.more), (100, true));
            assert_eq!(d.count("public", "orders", "status = 'paid'").await.unwrap(), 12500);
            let r = d.run("SELECT id, banned FROM customers ORDER BY id", 10, 0).await.unwrap();
            assert_eq!((r.rows.len(), r.more, r.rows[0][1].as_deref()), (10, true, Some("false")), "capped; booleans read as words");
            let e = d.read("UPDATE customers SET banned = true WHERE id = 1", 5, 5).await;
            assert!(e.is_err(), "Claude's read refuses a change");
            assert_eq!(d.rows_touched("DELETE FROM orders WHERE status = 'new'").await, Some(12500));
            assert!(d.explain("SELECT * FROM orders WHERE customer_id = 5").await.unwrap().contains("\"Plan\""));
        }
        // manual commit: a change and a schema change wait; a typo in between does not spoil them
        service::run(&o, "", "UPDATE customers SET banned = true WHERE id = 5", 5).await.unwrap();
        service::run(&o, "", "ALTER TABLE customers ADD COLUMN tern_x INT", 5).await.unwrap();
        assert!(service::run(&o, "", "SELEC nonsense", 5).await.is_err(), "a typo fails");
        assert_eq!(o.tx.lock().unwrap().1, 2, "both changes still wait");
        service::run(&o, "", "SELECT tern_x FROM customers LIMIT 1", 5).await.expect("the transaction is still usable after the error");
        service::commit(&o, false).await.unwrap();
        {
            let mut d = o.db.lock().await;
            let c = d.describe("public", "customers").await.unwrap();
            assert!(!c.columns.iter().any(|x| x.name == "tern_x"), "the schema change was rolled back too");
            let b = d.run("SELECT banned FROM customers WHERE id = 5", 5, 0).await.unwrap();
            assert_eq!(b.rows[0][0].as_deref(), Some("false"));
        }
        // Stop
        let o2 = o.clone();
        let h = tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_millis(300)).await; service::cancel(&o2).await });
        let t0 = std::time::Instant::now();
        let r = service::run(&o, "", "SELECT pg_sleep(10)", 5).await;
        assert!(r.is_err() && t0.elapsed() < std::time::Duration::from_secs(3), "stopped: {r:?}");
        h.await.unwrap().unwrap();
        service::disconnect("t-pg").await;
    });
}

fn ora_on() -> bool { std::env::var("TERN_ORA_TEST").is_ok() && std::env::var("TERN_ORACLE_CLIENT_DIR").is_ok() }
fn ora(id: &str, env: Env) -> DbConn { serde_json::from_value(serde_json::json!({"id": id, "name": "shop ora", "engine": "oracle", "host": "127.0.0.1", "port": 31521, "user": "shop", "database": "FREEPDB1", "env": match env { Env::Prod => "prod", Env::Staging => "staging", Env::Dev => "dev", Env::Local => "local" }})).unwrap() }

/// Oracle (TERN_ORA_TEST=1 and TERN_ORACLE_CLIENT_DIR, the test container on 31521): browse, page, read-only, manual
/// commit, auto commit, Stop, a PL/SQL block.
#[test]
#[ignore]
fn ora_browse_commit_and_stop() {
    if !ora_on() { return }
    rt().block_on(async {
        let o = service::connect(ora("t-ora", Env::Staging), "tern-test-pw".into()).await.unwrap();
        {
            let mut d = o.db.lock().await;
            let schemas = d.databases().await.unwrap();
            assert_eq!(schemas.first().map(String::as_str), Some("SHOP"), "your own schema first: {schemas:?}");
            let t = d.tables("SHOP").await.unwrap();
            assert!(t.iter().any(|x| x.name == "PAID_ORDERS" && x.kind == "view") && t.iter().any(|x| x.name == "ORDERS"), "{t:?}");
            let ds = d.describe("SHOP", "ORDERS").await.unwrap();
            assert!(ds.columns.iter().any(|c| c.name == "ID" && c.key == "PRI" && c.extra == "identity"), "{:?}", ds.columns);
            assert!(ds.columns.iter().any(|c| c.name == "STATUS" && c.default.as_deref() == Some("'new'")), "defaults read: {:?}", ds.columns);
            assert!(ds.fks.iter().any(|f| f.table == "CUSTOMERS"), "{:?}", ds.fks);
            assert!(ds.ddl.contains("CREATE TABLE \"SHOP\".\"ORDERS\""), "{}", ds.ddl);
            let p = d.page("SHOP", "ORDERS", "STATUS = 'paid'", Some(("ID", false)), 100, 100).await.unwrap();
            assert_eq!((p.rows.len(), p.more), (100, true));
            assert_eq!(d.count("SHOP", "ORDERS", "STATUS = 'paid'").await.unwrap(), 12500);
            let r = d.run("SELECT id, note FROM orders WHERE id < 700 ORDER BY id", 650, 0).await.unwrap();
            assert_eq!((r.rows.len(), r.more), (650, true), "every row up to the cap, long text (CLOB) included");
            assert_eq!(r.rows[0][1].as_deref(), Some("note 1"));
            assert!(d.read("UPDATE customers SET banned = 1 WHERE id = 1", 5, 5).await.is_err(), "Claude's read refuses a change");
            assert!(d.explain("SELECT * FROM orders WHERE customer_id = 5").await.unwrap().contains("ORDERS"));
        }
        service::run(&o, "", "UPDATE customers SET banned = 1 WHERE id = 6", 5).await.unwrap();
        assert_eq!(o.tx.lock().unwrap().1, 1, "waits for Commit");
        service::commit(&o, false).await.unwrap();
        { let mut d = o.db.lock().await; assert_eq!(d.run("SELECT banned FROM customers WHERE id = 6", 5, 0).await.unwrap().rows[0][0].as_deref(), Some("0"), "rolled back"); }
        // a PL/SQL block runs whole (manual: waits too)
        service::run(&o, "", "BEGIN\n  UPDATE customers SET banned = 1 WHERE id = 8;\nEND;", 5).await.expect("PL/SQL block");
        service::commit(&o, false).await.unwrap();
        // Stop
        let o2 = o.clone();
        let h = tokio::spawn(async move { tokio::time::sleep(std::time::Duration::from_millis(400)).await; service::cancel(&o2).await });
        let t0 = std::time::Instant::now();
        let r = service::run(&o, "", "SELECT COUNT(*) FROM all_objects a, all_objects b, all_objects c", 5).await;
        assert!(r.is_err() && t0.elapsed() < std::time::Duration::from_secs(5), "stopped: {r:?}");
        h.await.unwrap().unwrap();
        service::disconnect("t-ora").await;
        // auto commit (local): a change is saved at once
        let a = service::connect(ora("t-ora-auto", Env::Local), "tern-test-pw".into()).await.unwrap();
        service::run(&a, "", "UPDATE customers SET banned = 1 WHERE id = 9", 5).await.unwrap();
        service::disconnect("t-ora-auto").await;
        let b = service::connect(ora("t-ora-check", Env::Local), "tern-test-pw".into()).await.unwrap();
        { let mut d = b.db.lock().await; assert_eq!(d.run("SELECT banned FROM customers WHERE id = 9", 5, 0).await.unwrap().rows[0][0].as_deref(), Some("1"), "auto commit saved it"); d.run("UPDATE customers SET banned = 0 WHERE id = 9", 5, 0).await.unwrap(); }
        service::disconnect("t-ora-check").await;
    });
}

/// Oracle's Instant Client: downloaded from oracle.com, unpacked, and only used when signed by Oracle (TERN_ORA_INSTALL_TEST=1,
/// into TERN_ORACLE_CLIENT_DIR: never your home folder).
#[test]
#[ignore]
fn ora_instant_client_is_downloaded_and_checked() {
    if std::env::var("TERN_ORA_INSTALL_TEST").is_err() || std::env::var("TERN_ORACLE_CLIENT_DIR").is_err() { return }
    let dir = super::ora::client_dir();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!super::ora::client_installed());
    super::ora::ensure_client().expect("downloaded, signed by Oracle, loaded");
    assert!(super::ora::client_installed());
}

/// Through SSH with a password (TERN_SSHPW_TEST=1: the test SSH server on 32222 in front of the test PostgreSQL): ssh asks
/// Tern for the password, which comes from the Keychain (never a command line); a wrong one is said plainly.
#[test]
#[ignore]
fn db_through_ssh_with_a_password() {
    if std::env::var("TERN_SSHPW_TEST").is_err() { return }
    let bin = std::env::current_dir().unwrap().join("target/debug/tern-native");
    let kh = std::env::temp_dir().join(format!("tern-kh-{}", std::process::id()));
    unsafe { std::env::set_var("TERN_SSH_ASKPASS_BIN", &bin); std::env::set_var("TERN_SSH_KNOWN_HOSTS", &kh); }
    let mut c = pg("t-sshpw", Env::Local); c.host = "tern-pgtest".into(); c.port = 5432;
    c.ssh = Some(super::tunnel::Ssh { host: "127.0.0.1".into(), user: "tunnel".into(), port: 32222, key: String::new() });
    rt().block_on(async {
        crate::core::db::keychain::set("t-sshpw#ssh", "wrong-password").unwrap();
        let e = service::connect(c.clone(), "tern-test-pw".into()).await.err().expect("refused");
        assert!(e.contains("password"), "said plainly: {e}");
        crate::core::db::keychain::set("t-sshpw#ssh", "tern-ssh-pw").unwrap();
        let o = service::connect(c.clone(), "tern-test-pw".into()).await.expect("through the tunnel with the password");
        assert_eq!(o.db.lock().await.count("public", "orders", "").await.unwrap(), 50000);
        service::disconnect("t-sshpw").await;
        crate::core::db::keychain::remove("t-sshpw#ssh");
    });
    let _ = std::fs::remove_file(&kh);
}

/// (0.14.0) The databases that speak a protocol Tern has (PostgreSQL: CockroachDB, YugabyteDB, TimescaleDB, QuestDB,
/// pgvector…; MySQL: TiDB…), checked live through Tern's own drivers. TERN_WIRE_TEST holds one per line:
/// `name|engine|host|port|user|password|database`. Each: connect, list, make a table with a time column, write, page,
/// describe, a read (and a refused write), a change rolled back in a transaction, explain, the chart's time column.
#[test]
#[ignore]
fn wire_compatible_databases_work_through_terns_drivers() {
    let Ok(spec) = std::env::var("TERN_WIRE_TEST") else { return };
    let mut report = vec![]; let mut failed = vec![];
    for line in spec.lines().map(str::trim).filter(|l| !l.is_empty()) {
        let p: Vec<&str> = line.split('|').collect();
        let (name, engine, host, port, user, pass, db) = (p[0], p[1], p[2], p[3], p[4], p[5], p[6]);
        let cfg: DbConn = serde_json::from_value(serde_json::json!({"id": format!("wire-{name}"), "name": name, "engine": engine, "host": host, "port": port.parse::<u16>().unwrap(), "user": user, "database": db, "env": "local"})).unwrap();
        let r: Result<Vec<String>, String> = rt().block_on(async {
            let mut steps = vec![];
            let o = service::connect(cfg.clone(), pass.to_string()).await?;
            let mut d = o.db.lock().await;
            let dbs = d.databases().await?; steps.push(format!("databases {}", dbs.len()));
            let schema = if engine == "postgres" { "public".to_string() } else { db.to_string() };
            let ts = if name.to_lowercase().contains("quest") { "TIMESTAMP" } else if engine == "postgres" { "timestamp" } else { "datetime" };
            let _ = d.run("DROP TABLE IF EXISTS tern_wire", 10, 0).await;
            let lname = name.to_lowercase();
            let id_col = if lname.contains("quest") || lname.contains("timescale") { "id INT" } else { "id INT PRIMARY KEY" };
            let note = if lname.contains("quest") { "VARCHAR" } else { "VARCHAR(40)" };
            d.run(&format!("CREATE TABLE tern_wire ({id_col}, at {ts}, v DOUBLE PRECISION, note {note})").replace("DOUBLE PRECISION", if engine == "postgres" { "DOUBLE PRECISION" } else { "DOUBLE" }), 10, 0).await.map_err(|e| format!("create: {e}"))?;
            if name.to_lowercase().contains("timescale") { d.run("SELECT create_hypertable('tern_wire', 'at', migrate_data => true)", 10, 0).await.map_err(|e| format!("hypertable: {e}"))?; }
            for i in 1..=3 { d.run(&format!("INSERT INTO tern_wire (id, at, v, note) VALUES ({i}, '2026-12-1{i} 10:00:00', {i}.5, 'n{i}')"), 10, 0).await.map_err(|e| format!("insert: {e}"))?; }
            steps.push("create + insert".into());
            let t = d.tables(&schema).await.map_err(|e| format!("tables: {e}"))?;
            let me = t.iter().find(|x| x.name == "tern_wire").ok_or("tern_wire not listed")?; steps.push(format!("tables (kind {}{})", me.kind, if me.comment.is_empty() { String::new() } else { format!(", {}", me.comment) }));
            let desc = d.describe(&schema, "tern_wire").await.map_err(|e| format!("describe: {e}"))?; steps.push(format!("describe {} cols", desc.columns.len()));
            let page = d.page(&schema, "tern_wire", "v > 1", Some(("id", true)), 0, 2).await.map_err(|e| format!("page: {e}"))?;
            if page.rows.len() != 2 || !page.more { return Err(format!("page: {:?}", page.rows)) } steps.push("page".into());
            let n = d.count(&schema, "tern_wire", "").await.map_err(|e| format!("count: {e}"))?; if n != 3 { return Err(format!("count {n}")) }
            let r = d.read("SELECT at, v FROM tern_wire ORDER BY at", 10, 30).await.map_err(|e| format!("read: {e}"))?;
            if super::chart::chart(&r).is_none() { return Err(format!("no chart from {:?}", r.cols)) } steps.push("read + chart".into());
            if d.read("DELETE FROM tern_wire", 10, 30).await.is_ok() { return Err("a write passed as a read".into()) }
            match d.begin().await { Ok(()) => { d.run("UPDATE tern_wire SET v = 0 WHERE id = 1", 10, 0).await.map_err(|e| format!("update: {e}"))?; d.end(false).await.map_err(|e| format!("rollback: {e}"))?;
                let v = d.run("SELECT v FROM tern_wire WHERE id = 1", 10, 0).await?; if v.rows[0][0].as_deref() == Some("0") { return Err("the rollback kept the change".into()) } steps.push("transaction rolled back".into()); }
                Err(e) => steps.push(format!("no transactions ({e})")) }
            match d.explain("SELECT * FROM tern_wire WHERE id = 2").await { Ok(x) => steps.push(format!("explain {} chars", x.len())), Err(e) => steps.push(format!("explain failed: {e}")) }
            let _ = d.run("DROP TABLE tern_wire", 10, 0).await;
            drop(d); service::disconnect(&cfg.key()).await;
            Ok(steps)
        });
        match r { Ok(s) => report.push(format!("{name}: ok — {}", s.join(", "))), Err(e) => { report.push(format!("{name}: FAILED — {e}")); failed.push(name.to_string()); } }
    }
    eprintln!("{}", report.join("\n"));
    assert!(failed.is_empty(), "{report:#?}");
}

/// (0.14.0) A database without transactions (InfluxDB here, a fake server): a change that must wait for Commit (staging,
/// manual commit) waits in Tern; nothing reaches the database until Commit; Roll back drops it.
#[test]
fn changes_without_transactions_wait_in_tern_for_commit() {
    use super::web::fake::Fake;
    let f = rt().block_on(Fake::start());
    f.add("GET", "/ping", None, 200, "application/json", vec![("x-influxdb-version", "3.8.0"), ("x-influxdb-build", "Core")], r#"{"version":"3.8.0"}"#);
    f.on("POST", "/api/v3/write_lp", 204, "");
    let cfg: DbConn = serde_json::from_value(serde_json::json!({"id": "t-held", "name": "metrics", "engine": "influxdb", "host": f.addr, "database": "m", "env": "staging"})).unwrap();
    rt().block_on(async {
        let o = service::connect(cfg.clone(), "tok".into()).await.unwrap();
        assert!(!o.transactional);
        let r = service::run_held(&o, "cpu,host=a usage=0.5", true).await.unwrap();
        assert!(r.note.contains("Waits for Commit"), "{r:?}");
        assert_eq!(*o.tx.lock().unwrap(), (true, 1));
        assert!(f.last("POST", "/api/v3/write_lp").is_none(), "nothing written before Commit");
        service::commit(&o, true).await.unwrap();
        assert!(f.last("POST", "/api/v3/write_lp").is_some_and(|r| r.body.contains("usage=0.5")), "written at Commit");
        assert_eq!(*o.tx.lock().unwrap(), (false, 0));
        service::run_held(&o, "cpu,host=b usage=1", true).await.unwrap();
        let n = f.requests().len();
        service::commit(&o, false).await.unwrap();
        assert_eq!(f.requests().len(), n, "Roll back sends nothing");
        assert!(o.held.lock().unwrap().is_empty());
        service::disconnect(&cfg.key()).await;
    });
}
