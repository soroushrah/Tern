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
        let b: Option<i64> = { use mysql_async::prelude::*; d.conn.query_first("SELECT banned FROM customers WHERE id = 3").await.unwrap() };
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
        assert_ne!(oa.conn_id, ob.conn_id, "two server sessions");
        super::service::run(&oa, "", "UPDATE customers SET banned = 1 WHERE id = 11", 5).await.unwrap();
        assert_eq!(oa.tx.lock().unwrap().1, 1, "waits in console a");
        assert_eq!(ob.tx.lock().unwrap().1, 0, "console b has nothing waiting");
        let seen = super::service::run(&ob, "", "SELECT banned FROM customers WHERE id = 11", 5).await.unwrap();
        assert_eq!(seen.rows[0][0].as_deref(), Some("0"), "b does not see a's change before Commit");
        super::service::commit(&oa, false).await.unwrap();
        super::service::disconnect(&a.key()).await; super::service::disconnect(&b.key()).await;
    });
}
