//! (0.11.1) Database connections a project already names elsewhere, to bring into Tern without typing them again: a
//! `DATABASE_URL` in its `.env` (Rails, Prisma, Django, Laravel's URL form), DataGrip's `.idea/dataSources.xml` and
//! DBeaver's `.dbeaver/data-sources.json`. Passwords are never read from them (the person types each once, kept in the
//! Keychain as for any connection).
use super::config::{DbConn, Engine};
use serde_json::json;

/// A database URL (`mysql://user:pass@host:3306/db`, `postgres://…`, `jdbc:mysql://…`): its connection, password left out.
pub fn from_url(name: &str, url: &str) -> Option<DbConn> {
    let u = url.trim().trim_matches(['"', '\'']).trim_start_matches("jdbc:");
    let (scheme, rest) = u.split_once("://")?;
    let engine = match scheme.split('+').next().unwrap_or("") { "mysql" => Engine::Mysql, "mariadb" => Engine::Mariadb, "postgres" | "postgresql" => Engine::Postgres, _ => return None };
    let (auth, hostpart) = match rest.rsplit_once('@') { Some((a, h)) => (a, h), None => ("", rest) };
    let user = auth.split(':').next().unwrap_or("").to_string();
    let (hostport, path) = hostpart.split_once('/').unwrap_or((hostpart, ""));
    let database = path.split(['?', '#']).next().unwrap_or("").to_string();
    let (host, port) = match hostport.rsplit_once(':') { Some((h, p)) if !h.ends_with(']') || h.starts_with('[') => (h.to_string(), p.parse().unwrap_or(engine.default_port())), _ => (hostport.to_string(), engine.default_port()) };
    let host = if host.is_empty() { "127.0.0.1".to_string() } else { host.trim_matches(['[', ']']).to_string() };
    serde_json::from_value(json!({ "id": format!("db{}", crate::core::store::uid()), "name": name, "engine": engine, "host": host, "port": port, "user": user, "database": database })).ok()
}

/// The same, read again at most every 5 seconds (the Databases panel asks on every frame it draws).
static CACHE: std::sync::Mutex<Option<std::collections::HashMap<String, (std::time::Instant, Vec<(String, DbConn)>)>>> = std::sync::Mutex::new(None);
/// (0.12.0) Read a folder's again at the next ask (its .env changed; tests that share a folder start clean).
pub fn forget(root: &str) { if let Some(m) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { m.remove(root); } }
pub fn found_cached(root: &str) -> Vec<(String, DbConn)> {
    if let Some((t, v)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(root).cloned()) { if t.elapsed() < std::time::Duration::from_secs(5) { return v } }
    let v = found(root);
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(root.to_string(), (std::time::Instant::now(), v.clone()));
    v
}
/// What the project names: (where it came from, the connection).
pub fn found(root: &str) -> Vec<(String, DbConn)> {
    let mut v: Vec<(String, DbConn)> = vec![];
    let rd = |f: &str| std::fs::read_to_string(std::path::Path::new(root).join(f)).ok();
    for f in [".env", ".env.local", ".env.development"] {
        if let Some(t) = rd(f) { for l in t.lines() {
            let l = l.trim().trim_start_matches("export ");
            if let Some((k, val)) = l.split_once('=') { let k = k.trim(); if k == "DATABASE_URL" || k.ends_with("_DATABASE_URL") { if let Some(c) = from_url(&format!("{} ({f})", root.rsplit('/').next().unwrap_or("project")), val) { v.push((f.to_string(), c)); } } }
        } }
    }
    // DataGrip (and every JetBrains IDE): one data source per <data-source name="…">, its <jdbc-url>
    if let Some(t) = rd(".idea/dataSources.xml") {
        for part in t.split("<data-source ").skip(1) {
            let name = part.split("name=\"").nth(1).and_then(|x| x.split('"').next()).unwrap_or("DataGrip").to_string();
            let url = part.split("<jdbc-url>").nth(1).and_then(|x| x.split("</jdbc-url>").next()).unwrap_or("");
            if let Some(c) = from_url(&name, &url.replace("&amp;", "&")) { v.push((".idea/dataSources.xml".into(), c)); }
        }
    }
    // DBeaver: "connections": {id: {name, provider, configuration: {host, port, database, user, url}}}
    if let Some(j) = rd(".dbeaver/data-sources.json").and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        for (_, c) in j["connections"].as_object().into_iter().flatten() {
            let cfg = &c["configuration"]; let name = c["name"].as_str().unwrap_or("DBeaver");
            let conn = if let Some(u) = cfg["url"].as_str().filter(|u| u.contains("://")) { from_url(name, u) } else {
                let scheme = match c["provider"].as_str().unwrap_or("") { "mysql" => "mysql", "mariadb" => "mariadb", "postgresql" => "postgres", _ => "" };
                (!scheme.is_empty()).then(|| from_url(name, &format!("{scheme}://{}@{}:{}/{}", cfg["user"].as_str().unwrap_or(""), cfg["host"].as_str().unwrap_or(""), cfg["port"].as_str().unwrap_or(""), cfg["database"].as_str().unwrap_or("")))).flatten()
            };
            if let Some(c) = conn { v.push((".dbeaver/data-sources.json".into(), c)); }
        }
    }
    // the same database named twice (.env and .env.local): once
    let mut seen: Vec<(String, u16, String, String)> = vec![];
    v.retain(|(_, c)| { let k = (c.host.clone(), c.port, c.database.clone(), c.user.clone()); if seen.contains(&k) { false } else { seen.push(k); true } });
    v
}

#[cfg(test)]
mod tests {
    /// (0.11.1) A project's DATABASE_URL, DataGrip's data sources and DBeaver's connections become connections, never
    /// with a password.
    #[test]
    fn connections_named_elsewhere_are_found() {
        let d = std::env::temp_dir().join(format!("tern-dbfound-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join(".idea")).unwrap(); std::fs::create_dir_all(d.join(".dbeaver")).unwrap();
        std::fs::write(d.join(".env"), "APP=1\nDATABASE_URL=\"postgresql://app:s3cret@db.local:5433/shop?sslmode=require\"\n").unwrap();
        std::fs::write(d.join(".idea/dataSources.xml"), r#"<project><component name="DataSourceManagerImpl"><data-source source="LOCAL" name="Shop MySQL" uuid="1"><jdbc-url>jdbc:mysql://localhost:3307/shop</jdbc-url></data-source></component></project>"#).unwrap();
        std::fs::write(d.join(".dbeaver/data-sources.json"), r#"{"connections": {"x": {"name": "Maria", "provider": "mariadb", "configuration": {"host": "10.0.0.5", "port": "3306", "database": "crm", "user": "crm"}}}}"#).unwrap();
        let f = super::found(&d.to_string_lossy());
        let _ = std::fs::remove_dir_all(&d);
        let pick = |src: &str| f.iter().find(|x| x.0 == src).map(|x| x.1.clone()).unwrap();
        let pg = pick(".env"); assert_eq!((pg.host.as_str(), pg.port, pg.user.as_str(), pg.database.as_str()), ("db.local", 5433, "app", "shop"));
        assert!(!serde_json::to_string(&pg).unwrap().contains("s3cret"), "never the password");
        let my = pick(".idea/dataSources.xml"); assert_eq!((my.name.as_str(), my.port, my.engine), ("Shop MySQL", 3307, super::Engine::Mysql));
        let ma = pick(".dbeaver/data-sources.json"); assert_eq!((ma.host.as_str(), ma.database.as_str(), ma.user.as_str(), ma.engine), ("10.0.0.5", "crm", "crm", super::Engine::Mariadb));
    }
}
