//! (0.14.0) InfluxDB v1 / v2 / v3 over HTTP, as InfluxDB 3 Explorer and the v2 Data Explorer show it: databases
//! (buckets), measurements with their tags and fields, a time range, SQL (v3) or InfluxQL (all) or Flux (v2), results
//! as rows whose time column comes first (Tern's chart draws it).
//!
//! The APIs followed (checked 2026-12):
//! - v3 Core / Enterprise: https://docs.influxdata.com/influxdb3/core/api/ (OpenAPI:
//!   https://docs.influxdata.com/openapi/influxdb3-core-openapi.yml): GET /ping (x-influxdb-version, needs a token),
//!   GET /api/v3/configure/database?format=json, POST /api/v3/query_sql and /api/v3/query_influxql {db, q, format},
//!   POST /api/v3/write_lp?db=&precision=; `Authorization: Bearer <token>`.
//! - v2: https://docs.influxdata.com/influxdb/v2/api/ : GET /api/v2/buckets?org=, POST /api/v2/query?org= (Flux,
//!   annotated CSV), POST /api/v2/write?org=&bucket=&precision=, the v1 compatibility /query?db= (InfluxQL through a
//!   DBRP mapping); `Authorization: Token <token>`.
//! - v1: https://docs.influxdata.com/influxdb/v1/tools/api/ : /ping (X-Influxdb-Version), /query?db= (GET reads,
//!   POST changes), /write?db=; basic auth with the user and password.
use super::config::DbConn;
use super::driver::{Change, Col, Column, Describe, Index, Rows, TableInfo};
use super::safety::{Kind, Statement};
use super::web::Web;
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::time::{Duration, Instant};

pub struct Influx {
    web: Web,
    /// 1, 2 or 3
    ver: u8,
    /// as the server said it ("2.7.11", "3.8.0 Core")
    version: String,
    /// v2: the organization (name)
    org: String,
    /// the connection's default database / bucket
    default_db: String,
    /// the console's database: the last one browsed
    cur_db: String,
    /// v2 buckets without a DBRP mapping (InfluxQL refused): Flux is used for them
    flux_only: HashSet<String>,
    /// said once, in the first error of databases()
    said_version: bool,
}

/// Percent-encoding for a query string's value (unreserved characters kept).
pub fn enc(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
/// A name quoted for InfluxQL and for SQL.
fn qi(name: &str) -> String { format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\"")) }
fn qsql(name: &str) -> String { format!("\"{}\"", name.replace('"', "\"\"")) }

const KEEPS_POINTS: &str = "InfluxDB keeps points as written: delete a time range with a DELETE in the console, or write the point again with the same time and tags to replace its fields";

impl Influx {
    /// `cfg.host` is the address (http://host:8086; v3 Core listens on 8181); `pass` the token (v1: the password of
    /// `cfg.user`); `cfg.user` the v2 organization; `cfg.database` the default database or bucket.
    pub async fn connect(cfg: &DbConn, host: &str, port: u16, pass: &str) -> Result<Influx, String> {
        let mut web = Web::new(&cfg.host, 8086, (host, port), vec![], 30)?;
        // the version: /ping says it (v1, v2 without a token; v3 with one), else /health, else the v3 API itself
        let (mut version, st) = ping(&web, &[]).await?;
        let bearer = vec![("Authorization".to_string(), format!("Bearer {pass}"))];
        if version.is_empty() && (st == 401 || st == 403) && !pass.is_empty() {
            let (v, st2) = ping(&web, &bearer).await?;
            if st2 == 401 || st2 == 403 { return Err(format!("The database refused the token ({st2}).")) }
            version = v;
        }
        if version.is_empty() {
            if let Ok((200, t)) = web.raw("GET", "/health", None, "").await { version = serde_json::from_str::<Value>(&t).ok().and_then(|v| v["version"].as_str().map(str::to_string)).unwrap_or_default(); }
        }
        let ver = if version.is_empty() {
            // nothing said: a v3 answers its own API
            web.headers = bearer.clone();
            match web.raw("GET", "/api/v3/configure/database?format=json", None, "").await { Ok((st, _)) if st != 404 => 3, _ => 1 }
        } else {
            let v = version.trim_start_matches(['v', 'V']);
            if v.starts_with('3') { 3 } else if v.starts_with('2') { 2 } else if v.starts_with('1') || v.starts_with("0.") { 1 } else { 3 }
        };
        web.headers = auth(ver, &cfg.user, pass);
        let mut me = Influx { web, ver, version, org: cfg.user.trim().to_string(), default_db: cfg.schema.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| cfg.database.trim().to_string()), cur_db: String::new(), flux_only: HashSet::new(), said_version: false };
        // v2 without an organization written: the token's own (the first it sees)
        if ver == 2 && me.org.is_empty() && !pass.is_empty() {
            if let Ok(v) = me.web.get("/api/v2/orgs?limit=1").await { me.org = v.pointer("/orgs/0/name").and_then(|x| x.as_str()).unwrap_or("").to_string(); }
        }
        Ok(me)
    }
    fn says(&self) -> String { if self.version.is_empty() { format!("InfluxDB {}", self.ver) } else { format!("InfluxDB {}", self.version.trim_start_matches(['v', 'V'])) } }
    fn with_limit(&self, timeout_s: u32) -> Web { let mut w = self.web.clone(); if timeout_s > 0 { w.limit = Duration::from_secs(timeout_s as u64); } w }
    fn console_db(&self) -> String { if self.cur_db.is_empty() { self.default_db.clone() } else { self.cur_db.clone() } }

    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        let r = self.databases_now().await;
        match r {
            Err(e) if !self.said_version => { self.said_version = true; Err(format!("{e} ({} at this address)", self.says())) }
            r => { self.said_version = true; r }
        }
    }
    async fn databases_now(&mut self) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = match self.ver {
            3 => {
                let v = self.web.get("/api/v3/configure/database?format=json").await?;
                // [{"iox::database": "name"}, …] (the server) or {"databases": [...]} (the OpenAPI document)
                let mut names = vec![];
                if let Some(a) = v.as_array() { for o in a { if let Some(n) = o.get("iox::database").or_else(|| o.get("database")).or_else(|| o.get("name")).and_then(|x| x.as_str()) { names.push(n.to_string()) } } }
                if let Some(a) = v.get("databases").and_then(|x| x.as_array()) { names.extend(a.iter().filter_map(|x| x.as_str().map(str::to_string))); }
                names
            }
            2 => {
                let v = self.web.get(&format!("/api/v2/buckets?limit=100{}", self.org_q())).await?;
                v["buckets"].as_array().map(|a| a.iter().filter_map(|b| b["name"].as_str().map(str::to_string)).collect()).unwrap_or_default()
            }
            _ => { let r = self.influxql("", "SHOW DATABASES", false, 10_000, 0).await?; r.rows.iter().filter_map(|r| r.first().cloned().flatten()).collect() }
        };
        out.retain(|n| !n.starts_with('_'));
        out.sort();
        Ok(out)
    }
    fn org_q(&self) -> String { if self.org.is_empty() { String::new() } else { format!("&org={}", enc(&self.org)) } }

    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> {
        let names: Vec<String> = match self.ver {
            3 => {
                let r = self.sql(db, "SHOW TABLES", 100_000, 0).await?;
                let (s, n) = (col(&r, "table_schema"), col(&r, "table_name"));
                r.rows.iter().filter(|x| s.is_none_or(|i| x[i].as_deref() == Some("iox"))).filter_map(|x| n.and_then(|i| x[i].clone())).collect()
            }
            2 if self.flux_only.contains(db) => self.flux_list(&format!("import \"influxdata/influxdb/schema\"\nschema.measurements(bucket: {})", flux_str(db))).await?,
            2 => match self.influxql(db, "SHOW MEASUREMENTS", false, 100_000, 0).await {
                Ok(r) => r.rows.iter().filter_map(|r| r.first().cloned().flatten()).collect(),
                Err(e) if no_dbrp(&e) => { self.flux_only.insert(db.to_string()); return Box::pin(self.tables(db)).await }
                Err(e) => return Err(e),
            },
            _ => { let r = self.influxql(db, "SHOW MEASUREMENTS", false, 100_000, 0).await?; r.rows.iter().filter_map(|r| r.first().cloned().flatten()).collect() }
        };
        Ok(names.into_iter().map(|name| TableInfo { name, kind: "measurement".into(), rows: None, comment: String::new() }).collect())
    }

    pub async fn describe(&mut self, db: &str, m: &str) -> Result<Describe, String> {
        let mut tags: Vec<String> = vec![]; let mut fields: Vec<(String, String)> = vec![];
        let mut ddl = format!("{}\nDatabase: {db}\nMeasurement: {m}\n", self.says());
        match self.ver {
            3 => {
                let r = self.sql(db, &format!("SELECT column_name, data_type FROM information_schema.columns WHERE table_schema = 'iox' AND table_name = {} ORDER BY ordinal_position", lit_sql(m)), 10_000, 0).await?;
                let (ni, ti) = (col(&r, "column_name").unwrap_or(0), col(&r, "data_type").unwrap_or(1));
                for x in &r.rows {
                    let (n, t) = (x.get(ni).cloned().flatten().unwrap_or_default(), x.get(ti).cloned().flatten().unwrap_or_default());
                    if n == "time" { continue }
                    if t.starts_with("Dictionary") { tags.push(n) } else { fields.push((n, arrow_type(&t))) }
                }
            }
            2 if self.flux_only.contains(db) => {
                tags = self.flux_list(&format!("import \"influxdata/influxdb/schema\"\nschema.measurementTagKeys(bucket: {}, measurement: {})", flux_str(db), flux_str(m))).await?.into_iter().filter(|t| !t.starts_with('_')).collect();
                fields = self.flux_list(&format!("import \"influxdata/influxdb/schema\"\nschema.measurementFieldKeys(bucket: {}, measurement: {})", flux_str(db), flux_str(m))).await?.into_iter().map(|f| (f, "field".to_string())).collect();
            }
            _ => {
                let t = match self.influxql(db, &format!("SHOW TAG KEYS FROM {}", qi(m)), false, 10_000, 0).await {
                    Err(e) if self.ver == 2 && no_dbrp(&e) => { self.flux_only.insert(db.to_string()); return Box::pin(self.describe(db, m)).await }
                    r => r?,
                };
                tags = t.rows.iter().filter_map(|r| r.first().cloned().flatten()).collect();
                let f = self.influxql(db, &format!("SHOW FIELD KEYS FROM {}", qi(m)), false, 10_000, 0).await?;
                fields = f.rows.iter().map(|r| (r.first().cloned().flatten().unwrap_or_default(), r.get(1).cloned().flatten().unwrap_or_else(|| "field".into()))).collect();
                if self.ver == 1 {
                    if let Ok(rp) = self.influxql(db, &format!("SHOW RETENTION POLICIES ON {}", qi(db)), false, 100, 0).await {
                        for r in &rp.rows { ddl.push_str(&format!("Retention policy: {} ({}){}\n", r.first().cloned().flatten().unwrap_or_default(), r.get(1).cloned().flatten().unwrap_or_default(), if r.iter().any(|c| c.as_deref() == Some("true")) { ", default" } else { "" })); }
                    }
                }
            }
        }
        if self.ver == 2 {
            if let Ok(v) = self.web.get(&format!("/api/v2/buckets?name={}{}", enc(db), self.org_q())).await {
                let secs = v.pointer("/buckets/0/retentionRules/0/everySeconds").and_then(|x| x.as_u64()).unwrap_or(0);
                ddl.push_str(&format!("Retention: {}\n", if secs == 0 { "forever".to_string() } else { format!("{} h", secs / 3600) }));
            }
        }
        ddl.push_str(&format!("Tags: {}\nFields: {}\n", tags.join(", "), fields.iter().map(|(n, t)| format!("{n} ({t})")).collect::<Vec<_>>().join(", ")));
        let mut columns = vec![Column { name: "time".into(), ty: "timestamp".into(), nullable: false, key: "PRI".into(), ..Default::default() }];
        columns.extend(tags.into_iter().map(|t| Column { name: t, ty: "string".into(), nullable: true, extra: "tag".into(), ..Default::default() }));
        columns.extend(fields.into_iter().map(|(f, t)| Column { name: f, ty: t, nullable: true, extra: "field".into(), ..Default::default() }));
        Ok(Describe { columns, indexes: vec![Index { name: "time".into(), columns: vec!["time".into()], unique: false }], fks: vec![], ddl })
    }
    pub async fn routines(&mut self, _db: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![]) }

    /// One statement as typed in the console: SQL (v3), InfluxQL, Flux (v2), or points in line protocol to write.
    /// A first line `-- db: name` chooses the database; `-- sql` / `-- influxql` the language (v3).
    pub async fn run(&mut self, text: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let t0 = Instant::now();
        let (db_line, lang, body) = directives(text);
        let db = db_line.unwrap_or_else(|| self.console_db());
        let body = body.trim().trim_end_matches(';').trim().to_string();
        if body.is_empty() { return Err("Nothing to run".into()) }
        let mut r = if let Some(lines) = line_protocol(&body) {
            if db.is_empty() { return Err(no_db()) }
            let n = self.write_lp(&db, &lines.join("\n"), false, timeout_s).await?;
            Rows { affected: n, note: format!("{n} point{} written to {db}", if n == 1 { "" } else { "s" }), ..Default::default() }
        } else if is_flux(&body) {
            if self.ver != 2 { return Err(format!("Flux is InfluxDB 2's language; this is {}: use {}", self.says(), if self.ver == 3 { "SQL or InfluxQL" } else { "InfluxQL" })) }
            let mut r = self.flux(&body, timeout_s).await?;
            if r.rows.len() > limit { r.rows.truncate(limit); r.more = true; }
            r
        } else if self.ver == 3 && uses_sql(lang, &body) {
            if db.is_empty() { return Err(no_db()) }
            self.sql(&db, &capped(&body, limit), limit, timeout_s).await?
        } else {
            let st = classify(&body);
            self.influxql(&db, &capped(&body, limit), st.kind != Kind::Read, limit, timeout_s).await?
        };
        r.ms = t0.elapsed().as_millis() as u64;
        if r.note.is_empty() { r.note = self.says(); }
        Ok(r)
    }
    /// Claude's reads: only a read, one statement; v1/v2 InfluxQL goes by GET, which the server keeps to reads, and
    /// v3's query endpoints never write.
    pub async fn read(&mut self, text: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let st = classify(text);
        if st.kind != Kind::Read { return Err(format!("Not a read ({}): it needs permission to change data", st.verb)) }
        if !is_flux(text) && super::safety::split(&directives(text).2).len() > 1 { return Err("One statement at a time".into()) }
        self.run(text, limit, if timeout_s == 0 { 30 } else { timeout_s }).await
    }

    /// A page of a measurement, newest first; `filter` may hold `$range(<from>,<to>)` (unix seconds, `now`, or a
    /// negative number: that many seconds before now) and a condition in the language used (SQL on v3, InfluxQL on
    /// v1 / v2), joined with AND.
    pub async fn page(&mut self, db: &str, m: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        let t0 = Instant::now();
        let mut r = if self.ver == 3 {
            let w = where_of(filter, Lang::Sql);
            let ord = match order { Some((c, desc)) => format!("{} {}", qsql(c), if desc { "DESC" } else { "ASC" }), None => "time DESC".into() };
            self.sql(db, &format!("SELECT * FROM {}{w} ORDER BY {ord} LIMIT {} OFFSET {offset}", qsql(m), limit + 1), limit + 1, 30).await?
        } else if self.ver == 2 && self.flux_only.contains(db) {
            self.flux_page(db, m, filter, order, offset, limit).await?
        } else {
            let w = where_of(filter, Lang::InfluxQl);
            // InfluxQL sorts by time only
            let desc = match order { Some((c, d)) if c == "time" => d, _ => true };
            match self.influxql(db, &format!("SELECT * FROM {}{w} ORDER BY time {} LIMIT {} OFFSET {offset}", qi(m), if desc { "DESC" } else { "ASC" }, limit + 1), false, limit + 1, 30).await {
                Err(e) if self.ver == 2 && no_dbrp(&e) => { self.flux_only.insert(db.to_string()); return Box::pin(self.page(db, m, filter, order, offset, limit)).await }
                r => r?,
            }
        };
        if r.rows.len() > limit { r.rows.truncate(limit); r.more = true; }
        time_first(&mut r);
        r.ms = t0.elapsed().as_millis() as u64;
        Ok(r)
    }
    pub async fn count(&mut self, db: &str, m: &str, filter: &str) -> Result<u64, String> {
        if self.ver == 3 {
            let r = self.sql(db, &format!("SELECT COUNT(*) AS n FROM {}{}", qsql(m), where_of(filter, Lang::Sql)), 1, 30).await?;
            return Ok(r.rows.first().and_then(|x| x.first().cloned().flatten()).and_then(|n| n.parse().ok()).unwrap_or(0))
        }
        if self.ver == 2 && self.flux_only.contains(db) {
            let (from, to, rest) = range_parts(filter);
            if !rest.trim().is_empty() { return Err(flux_filter()) }
            let r = self.flux(&format!("from(bucket: {})\n  |> range(start: {}, stop: {})\n  |> filter(fn: (r) => r._measurement == {})\n  |> group()\n  |> count()", flux_str(db), flux_time(from.as_deref(), true), flux_time(to.as_deref(), false), flux_str(m)), 30).await?;
            let i = col(&r, "_value");
            return Ok(r.rows.first().and_then(|x| i.and_then(|i| x[i].clone())).and_then(|n| n.parse().ok()).unwrap_or(0))
        }
        // InfluxQL counts each field: the largest is the number of points
        let r = self.influxql(db, &format!("SELECT COUNT(*) FROM {}{}", qi(m), where_of(filter, Lang::InfluxQl)), false, 10, 30).await?;
        Ok(r.rows.iter().flat_map(|x| x.iter().skip(1)).filter_map(|c| c.as_deref().and_then(|n| n.parse::<u64>().ok())).max().unwrap_or(0))
    }
    pub async fn rows_touched(&mut self, _text: &str) -> Option<u64> { None }
    pub async fn exec(&mut self, text: &str) -> Result<(), String> {
        // no transactions: BEGIN / COMMIT / ROLLBACK have nothing to do
        if matches!(super::safety::classify(text).kind, Kind::Tx) { return Ok(()) }
        self.run(text, 1, 0).await.map(|_| ())
    }
    pub async fn explain(&mut self, text: &str) -> Result<String, String> {
        let (db, lang, body) = directives(text);
        let db = db.unwrap_or_else(|| self.console_db());
        let body = body.trim().trim_end_matches(';').trim().to_string();
        if line_protocol(&body).is_some() { return Err("Points to write have no query plan".into()) }
        if is_flux(&body) { return Err("InfluxDB gives no plan for Flux through its API (Flux has its own profiler: import \"profiler\")".into()) }
        let st = classify(&body);
        if st.kind != Kind::Read { return Err(format!("Only a read has a plan ({})", st.verb)) }
        let r = if self.ver == 3 && uses_sql(lang, &body) { self.sql(&db, &format!("EXPLAIN {body}"), 10_000, 30).await? }
            else { self.influxql(&db, &format!("EXPLAIN {body}"), false, 10_000, 30).await.map_err(|e| format!("This InfluxDB gives no plan for that ({e})"))? };
        Ok(r.rows.iter().map(|x| x.iter().map(|c| c.clone().unwrap_or_default()).collect::<Vec<_>>().join("\n")).collect::<Vec<_>>().join("\n\n"))
    }
    /// A new point from the grid or Claude: values {"tags": {…}, "fields": {…}, "time": RFC 3339 or nanoseconds}.
    /// Points cannot be changed or deleted one by one.
    pub async fn change(&mut self, db: &str, m: &str, c: &Change) -> Result<u64, String> {
        if c.op != "save" || c.key.is_some() { return Err(KEEPS_POINTS.into()) }
        let line = point_line(m, &c.values)?;
        self.write_lp(db, &line, true, 30).await
    }

    // ---- the APIs ----

    /// v3 SQL; rows of the answer's JSON objects.
    async fn sql(&self, db: &str, q: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let v = self.with_limit(timeout_s).post("/api/v3/query_sql", &json!({ "db": db, "q": q, "format": "json" })).await?;
        Ok(rows_of_objects(&v, limit))
    }
    /// InfluxQL: v3 /api/v3/query_influxql; v1 and v2 /query (GET for reads, POST for changes).
    async fn influxql(&self, db: &str, q: &str, change: bool, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let w = self.with_limit(timeout_s);
        if self.ver == 3 {
            let v = w.post("/api/v3/query_influxql", &json!({ "db": db, "q": q, "format": "json" })).await?;
            if v.get("results").is_some() { return rows_of_results(&v, limit) }
            return Ok(rows_of_objects(&v, limit))
        }
        let dbq = if db.is_empty() { String::new() } else { format!("db={}&", enc(db)) };
        let (st, text) = if change { w.raw("POST", &format!("/query?{dbq}"), Some(format!("q={}", enc(q))), "application/x-www-form-urlencoded").await? }
            else { w.raw("GET", &format!("/query?{dbq}q={}", enc(q)), None, "").await? };
        if st >= 400 { return Err(super::web::message(st, &text)) }
        let v: Value = serde_json::from_str(&text).map_err(|e| format!("The database answered something that is not JSON ({e})"))?;
        rows_of_results(&v, limit)
    }
    /// v2 Flux: the annotated CSV as one row set (a "table" column tells the tables apart).
    async fn flux(&self, q: &str, timeout_s: u32) -> Result<Rows, String> {
        let body = json!({ "query": q, "type": "flux", "dialect": { "annotations": ["datatype", "group", "default"], "header": true, "delimiter": "," } }).to_string();
        let (st, text) = self.with_limit(timeout_s).raw("POST", &format!("/api/v2/query?org={}", enc(&self.org)), Some(body), "application/json").await?;
        if st >= 400 { return Err(super::web::message(st, &text)) }
        flux_csv(&text)
    }
    /// The one column of a Flux schema function (its _value), as a list.
    async fn flux_list(&self, q: &str) -> Result<Vec<String>, String> {
        let r = self.flux(q, 30).await?;
        let Some(i) = col(&r, "_value") else { return Ok(vec![]) };
        Ok(r.rows.iter().filter_map(|x| x[i].clone()).collect())
    }
    /// A page through Flux (a v2 bucket with no DBRP mapping): the time range only.
    async fn flux_page(&self, db: &str, m: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        let (from, to, rest) = range_parts(filter);
        if !rest.trim().is_empty() { return Err(flux_filter()) }
        let desc = match order { Some((c, d)) if c == "time" || c == "_time" => d, _ => true };
        let q = format!("from(bucket: {})\n  |> range(start: {}, stop: {})\n  |> filter(fn: (r) => r._measurement == {})\n  |> pivot(rowKey: [\"_time\"], columnKey: [\"_field\"], valueColumn: \"_value\")\n  |> drop(columns: [\"_start\", \"_stop\", \"_measurement\"])\n  |> group()\n  |> sort(columns: [\"_time\"], desc: {desc})\n  |> limit(n: {}, offset: {offset})",
            flux_str(db), flux_time(from.as_deref(), true), flux_time(to.as_deref(), false), flux_str(m), limit + 1);
        let mut r = self.flux(&q, 30).await?;
        if let Some(i) = col(&r, "table") { r.cols.remove(i); for x in r.rows.iter_mut() { x.remove(i); } }
        if let Some(i) = col(&r, "_time") { r.cols[i].name = "time".into(); }
        Ok(r)
    }
    /// Points in line protocol; how many lines were written. `ns`: the times are nanoseconds (else the server's
    /// default: nanoseconds on v1 / v2, found from their size on v3).
    async fn write_lp(&self, db: &str, lines: &str, ns: bool, timeout_s: u32) -> Result<u64, String> {
        let n = lines.lines().filter(|l| !l.trim().is_empty() && !l.trim_start().starts_with('#')).count() as u64;
        let path = match self.ver {
            3 => format!("/api/v3/write_lp?db={}{}", enc(db), if ns { "&precision=nanosecond" } else { "" }),
            2 => format!("/api/v2/write?org={}&bucket={}{}", enc(&self.org), enc(db), if ns { "&precision=ns" } else { "" }),
            _ => format!("/write?db={}{}", enc(db), if ns { "&precision=ns" } else { "" }),
        };
        let (st, text) = self.with_limit(timeout_s).raw("POST", &path, Some(lines.to_string()), "text/plain; charset=utf-8").await?;
        if st >= 400 { return Err(super::web::message(st, &text)) }
        Ok(n)
    }
}

/// GET /ping: the version the server says (a header) and the status.
async fn ping(web: &Web, headers: &[(String, String)]) -> Result<(String, u16), String> {
    let mut r = web.client.get(format!("{}/ping", web.base)).timeout(web.limit);
    for (k, v) in headers { r = r.header(k.as_str(), v.as_str()); }
    let resp = r.send().await.map_err(|e| {
        let s = format!("{e:?}");
        if e.is_timeout() { "No answer in time (is the address right? is it running?)".to_string() }
        else if e.is_connect() && (s.contains("Connection refused") || s.contains("os error 61") || s.contains("os error 111")) { "Nothing answered at that address (is the database running? is the port right? InfluxDB 3 Core listens on 8181)".to_string() }
        else { format!("Could not reach InfluxDB: {e}") }
    })?;
    let st = resp.status().as_u16();
    let h = |n: &str| resp.headers().get(n).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let mut v = h("x-influxdb-version");
    let build = h("x-influxdb-build");
    if !v.is_empty() && !build.is_empty() && v.starts_with('3') { v = format!("{v} {build}"); }
    if v.is_empty() && st == 200 { v = resp.text().await.ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|j| j["version"].as_str().map(str::to_string)).unwrap_or_default(); }
    Ok((v, st))
}
/// The headers each version wants: v3 Bearer, v2 Token, v1 basic auth (user + password) when a user is set.
fn auth(ver: u8, user: &str, pass: &str) -> Vec<(String, String)> {
    use base64::Engine as _;
    if pass.is_empty() { return vec![] }
    match ver {
        3 => vec![("Authorization".into(), format!("Bearer {pass}"))],
        2 => vec![("Authorization".into(), format!("Token {pass}"))],
        _ if !user.trim().is_empty() => vec![("Authorization".into(), format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{}:{pass}", user.trim()))))],
        _ => vec![("Authorization".into(), format!("Token {pass}"))],
    }
}
fn no_db() -> String { "Choose a database: open one in the tree, or write a first line -- db: name".into() }
fn flux_filter() -> String { "This bucket has no InfluxQL mapping (DBRP), so only the time range filters it here; write a Flux query in the console for more".into() }
/// InfluxQL through /query needs a DBRP mapping on v2.
fn no_dbrp(e: &str) -> bool { let l = e.to_lowercase(); l.contains("dbrp") || l.contains("database not found") }
fn lit_sql(s: &str) -> String { format!("'{}'", s.replace('\'', "''")) }
fn flux_str(s: &str) -> String { format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"")) }
/// A number of seconds before now ("-3600").
fn ago(t: &str) -> Option<&str> { t.strip_prefix('-').filter(|s| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit())) }
fn digits(t: &str) -> bool { !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) }
/// A Flux range bound: unix seconds as they are, -N as N seconds ago, now as now(); nothing: the last 30 days / now.
fn flux_time(t: Option<&str>, start: bool) -> String {
    match t.map(str::trim) {
        Some(s) if s.eq_ignore_ascii_case("now") => "now()".into(),
        Some(s) if ago(s).is_some() => format!("-{}s", ago(s).unwrap()),
        Some(s) if !s.is_empty() => s.to_string(),
        _ => if start { "-30d".into() } else { "now()".into() },
    }
}
/// The index of a column by name.
fn col(r: &Rows, name: &str) -> Option<usize> { r.cols.iter().position(|c| c.name == name) }
/// The time column first (Tern's chart takes the first time column).
fn time_first(r: &mut Rows) {
    if let Some(i) = col(r, "time").filter(|i| *i > 0) {
        let c = r.cols.remove(i); r.cols.insert(0, c);
        for x in r.rows.iter_mut() { let v = x.remove(i); x.insert(0, v); }
    }
    if let Some(c) = r.cols.first_mut().filter(|c| c.name == "time") { c.ty = "timestamp".into(); }
}
/// A readable type for Arrow's.
fn arrow_type(t: &str) -> String {
    match t { "Float64" | "Float32" => "float", "Int64" | "Int32" => "integer", "UInt64" | "UInt32" => "unsigned", "Utf8" | "LargeUtf8" | "Utf8View" => "string", "Boolean" => "boolean", _ if t.starts_with("Timestamp") => "timestamp", _ => t }.to_string()
}

/// The `-- db: name`, `-- sql` and `-- influxql` lines at the top (other comments there skipped), and the rest.
fn directives(text: &str) -> (Option<String>, Option<&'static str>, String) {
    let mut db = None; let mut lang = None; let mut rest = vec![]; let mut top = true;
    for l in text.lines() {
        let t = l.trim();
        if top {
            if let Some(c) = t.strip_prefix("--") {
                let c = c.trim(); let lc = c.to_lowercase();
                if lc.starts_with("db:") { db = Some(c[3..].trim().trim_matches('"').to_string()); }
                else if lc == "sql" { lang = Some("sql"); }
                else if lc == "influxql" { lang = Some("influxql"); }
                continue
            }
            if t.is_empty() { continue }
            top = false;
        }
        rest.push(l);
    }
    (db, lang, rest.join("\n"))
}
/// Flux: a pipe or a from(bucket: …).
fn is_flux(t: &str) -> bool { let s: String = t.chars().filter(|c| !c.is_whitespace()).collect(); s.contains("|>") || s.contains("from(bucket:") || s.starts_with("import\"") || s.starts_with("buckets()") }
/// InfluxQL rather than SQL (v3 takes both): its own SHOW commands, durations like now() - 1h, GROUP BY time(…).
fn is_influxql(t: &str) -> bool {
    let u = t.to_uppercase(); let w: Vec<&str> = u.split_whitespace().collect();
    if w.first() == Some(&"SHOW") && matches!(w.get(1), Some(&"MEASUREMENTS") | Some(&"TAG") | Some(&"FIELD") | Some(&"RETENTION") | Some(&"SERIES") | Some(&"DATABASES")) { return true }
    static DUR: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = DUR.get_or_init(|| regex::Regex::new(r"(?i)now\(\)\s*[-+]\s*\d+(ns|u|µ|ms|s|m|h|d|w)\b|group\s+by\s+time\s*\(").unwrap());
    re.is_match(t)
}
/// v3: SQL unless the text is InfluxQL (or a first line says which).
fn uses_sql(lang: Option<&str>, body: &str) -> bool { lang != Some("influxql") && (lang == Some("sql") || !is_influxql(body)) }
/// A SELECT without LIMIT fetches one more row than shown (to know there are more), not the whole measurement.
fn capped(body: &str, limit: usize) -> String {
    let st = super::safety::classify(body);
    if st.verb == "SELECT" && !body.to_uppercase().split(|c: char| !c.is_alphanumeric()).any(|w| w == "LIMIT") { format!("{body} LIMIT {}", limit + 1) } else { body.to_string() }
}

#[derive(Clone, Copy, PartialEq)]
enum Lang { Sql, InfluxQl }
/// `$range(from,to)` taken out of a filter: (from, to, the rest).
fn range_parts(filter: &str) -> (Option<String>, Option<String>, String) {
    let mut rest = filter.to_string(); let (mut from, mut to) = (None, None);
    while let Some(i) = rest.find("$range(") {
        let Some(j) = rest[i..].find(')').map(|j| i + j) else { break };
        let inner = rest[i + 7..j].to_string();
        let (a, b) = inner.split_once(',').unwrap_or((&inner, ""));
        let (a, b) = (a.trim(), b.trim());
        if !a.is_empty() { from = Some(a.to_string()); }
        if !b.is_empty() { to = Some(b.to_string()); }
        rest.replace_range(i..=j, " ");
    }
    // the AND that joined the range to the rest
    let mut r = rest.trim().to_string();
    loop {
        let u = r.to_uppercase();
        if u.starts_with("AND ") { r = r[4..].trim().to_string(); } else if u.ends_with(" AND") { r = r[..r.len() - 4].trim().to_string(); } else { break }
    }
    (from, to, r)
}
/// The WHERE of a page or count: the time range in this language, and the rest as typed (joined with AND).
fn where_of(filter: &str, lang: Lang) -> String {
    let (from, to, rest) = range_parts(filter);
    let bound = |t: &str| -> String {
        let t = t.trim();
        if t.eq_ignore_ascii_case("now") { return "now()".into() }
        if let Some(n) = ago(t) { return match lang { Lang::Sql => format!("now() - INTERVAL '{n} seconds'"), Lang::InfluxQl => format!("now() - {n}s") } }
        if digits(t) { return match lang { Lang::Sql => format!("to_timestamp({t})"), Lang::InfluxQl => format!("{t}s") } }
        t.to_string()
    };
    let mut conds = vec![];
    if let Some(f) = from { conds.push(format!("time >= {}", bound(&f))); }
    if let Some(t) = to { conds.push(format!("time <= {}", bound(&t))); }
    if !rest.is_empty() { conds.push(if conds.is_empty() { rest } else { format!("({rest})") }); }
    if conds.is_empty() { String::new() } else { format!(" WHERE {}", conds.join(" AND ")) }
}

/// A JSON value as a cell.
fn cell(v: &Value) -> Option<String> { match v { Value::Null => None, Value::String(s) => Some(s.clone()), x => Some(x.to_string()) } }
/// "2024-02-02T12:00:00" (Arrow's JSON, no zone): RFC 3339 in UTC.
fn rfc3339(s: &str) -> Option<String> {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})?$").unwrap());
    let c = re.captures(s)?;
    Some(if c.get(2).is_some() { s.to_string() } else { format!("{s}Z") })
}
fn json_type(x: &Value) -> String { match x { Value::Null => "null", Value::Bool(_) => "boolean", Value::Number(n) => if n.is_f64() { "float" } else { "integer" }, Value::String(_) => "string", _ => "json" }.to_string() }
fn typed(name: String, ty: String) -> Col { Col { ty: if name == "time" { "timestamp".into() } else if ty.is_empty() || ty == "null" { "string".into() } else { ty }, name } }
/// v3's JSON: an array of objects (a null is left out of its object): columns in the order first seen.
fn rows_of_objects(v: &Value, limit: usize) -> Rows {
    let empty = vec![]; let a = v.as_array().unwrap_or(&empty);
    let mut names: Vec<String> = vec![];
    for o in a { if let Some(m) = o.as_object() { for k in m.keys() { if !names.contains(k) { names.push(k.clone()) } } } }
    let mut r = Rows::default();
    let mut tys: Vec<String> = vec![String::new(); names.len()];
    for o in a.iter() {
        if r.rows.len() >= limit { r.more = true; break }
        r.rows.push(names.iter().enumerate().map(|(i, n)| { let x = &o[n]; if tys[i].is_empty() || tys[i] == "null" { tys[i] = json_type(x); } cell(x) }).collect());
    }
    r.cols = names.into_iter().zip(tys).map(|(n, t)| typed(n, t)).collect();
    times_rfc3339(&mut r);
    r
}
/// Columns whose every value is a timestamp: typed "timestamp", cells in RFC 3339 (UTC).
fn times_rfc3339(r: &mut Rows) {
    for i in 0..r.cols.len() {
        if r.cols[i].ty != "string" && r.cols[i].ty != "timestamp" { continue }
        let all = r.rows.iter().filter_map(|x| x[i].as_deref()).all(|s| rfc3339(s).is_some()) && r.rows.iter().any(|x| x[i].is_some());
        if !all { continue }
        r.cols[i].ty = "timestamp".into();
        for x in r.rows.iter_mut() { if let Some(s) = x[i].as_deref().and_then(rfc3339) { x[i] = Some(s) } }
    }
}
/// InfluxQL's JSON: {"results": [{"series": [{"name", "tags", "columns", "values"}], "error"}]}; the series of the
/// first result as one row set (a series' tags as columns; its name too when there are several).
fn rows_of_results(v: &Value, limit: usize) -> Result<Rows, String> {
    if let Some(e) = v["error"].as_str() { return Err(format!("InfluxDB said: {e}")) }
    let res = &v["results"][0];
    if let Some(e) = res["error"].as_str() { return Err(format!("InfluxDB said: {e}")) }
    let empty = vec![]; let series = res["series"].as_array().unwrap_or(&empty);
    let mut r = Rows::default();
    let several = series.len() > 1;
    let mut tag_keys: Vec<String> = vec![]; let mut names: Vec<String> = vec![];
    for s in series {
        if let Some(t) = s["tags"].as_object() { for k in t.keys() { if !tag_keys.contains(k) { tag_keys.push(k.clone()) } } }
        for c in s["columns"].as_array().unwrap_or(&empty) { let c = c.as_str().unwrap_or("").to_string(); if !names.contains(&c) && !tag_keys.contains(&c) { names.push(c) } }
    }
    let mut all: Vec<String> = vec![]; if several { all.push("name".into()); }
    all.extend(tag_keys.iter().cloned()); all.extend(names.iter().cloned());
    let mut tys = vec![String::new(); all.len()];
    'outer: for s in series {
        let cols: Vec<String> = s["columns"].as_array().unwrap_or(&empty).iter().map(|c| c.as_str().unwrap_or("").to_string()).collect();
        for row in s["values"].as_array().unwrap_or(&empty) {
            if r.rows.len() >= limit { r.more = true; break 'outer }
            let mut out: Vec<Option<String>> = vec![None; all.len()];
            for (i, n) in all.iter().enumerate() {
                let x = if several && i == 0 { s["name"].clone() } else if let Some(j) = cols.iter().position(|c| c == n) { row[j].clone() } else { s["tags"][n].clone() };
                if tys[i].is_empty() || tys[i] == "null" { tys[i] = json_type(&x); }
                out[i] = cell(&x);
            }
            r.rows.push(out);
        }
    }
    r.cols = all.into_iter().zip(tys).map(|(n, t)| typed(n, t)).collect();
    times_rfc3339(&mut r);
    Ok(r)
}

/// CSV records (RFC 4180: quotes, "" inside quotes, line breaks inside quotes); an empty line is an empty record.
fn csv(text: &str) -> Vec<Vec<String>> {
    let mut out = vec![]; let mut rec: Vec<String> = vec![]; let mut f = String::new(); let mut q = false; let mut chars = text.chars().peekable(); let mut any = false;
    while let Some(c) = chars.next() {
        if q { if c == '"' { if chars.peek() == Some(&'"') { f.push('"'); chars.next(); } else { q = false } } else { f.push(c) } continue }
        match c {
            '"' => { q = true; any = true }
            ',' => { rec.push(std::mem::take(&mut f)); any = true }
            '\r' => {}
            '\n' => { if any { rec.push(std::mem::take(&mut f)); } out.push(std::mem::take(&mut rec)); any = false }
            _ => { f.push(c); any = true }
        }
    }
    if any { rec.push(f); out.push(rec); }
    out
}
/// Flux's annotated CSV (#datatype, #group, #default, a header per table, a blank line between results): one row set
/// with the columns of every table, "table" kept to tell them apart, _time first.
fn flux_csv(text: &str) -> Result<Rows, String> {
    let mut r = Rows::default();
    let mut header: Vec<String> = vec![]; let mut types: Vec<String> = vec![]; let mut fresh = true;
    let mut rows: Vec<Vec<(String, String)>> = vec![];
    for rec in csv(text) {
        if rec.iter().all(|x| x.is_empty()) { fresh = true; types.clear(); continue }
        if rec[0].starts_with('#') { if rec[0] == "#datatype" { types = rec[1..].to_vec(); } fresh = true; continue }
        if fresh { header = rec[1..].to_vec(); fresh = false; continue }
        let vals = &rec[1.min(rec.len())..];
        if header.iter().any(|h| h == "error") && (header.len() <= 2 || header.iter().any(|h| h == "reference")) {
            let i = header.iter().position(|h| h == "error").unwrap_or(0);
            return Err(format!("InfluxDB said: {}", vals.get(i).cloned().unwrap_or_default()))
        }
        let mut row = vec![];
        for (i, h) in header.iter().enumerate() {
            if h == "result" { continue }
            let ty = types.get(i).cloned().unwrap_or_default();
            let ty = if ty.starts_with("dateTime") { "timestamp".to_string() } else { match ty.as_str() { "long" => "integer".into(), "unsignedLong" => "unsigned".into(), "double" => "float".into(), "" => "string".into(), t => t.to_string() } };
            if !r.cols.iter().any(|c| &c.name == h) { r.cols.push(Col { name: h.clone(), ty }); }
            row.push((h.clone(), vals.get(i).cloned().unwrap_or_default()));
        }
        rows.push(row);
    }
    for row in rows { r.rows.push(r.cols.iter().map(|c| row.iter().find(|(h, _)| h == &c.name).map(|(_, v)| v.clone()).filter(|v| !v.is_empty())).collect()); }
    if let Some(i) = r.cols.iter().position(|c| c.name == "_time").filter(|i| *i > 0) { let c = r.cols.remove(i); r.cols.insert(0, c); for x in r.rows.iter_mut() { let v = x.remove(i); x.insert(0, v); } }
    Ok(r)
}

/// The parts of a line-protocol line, split on spaces outside double quotes and not escaped.
fn lp_parts(l: &str) -> Vec<String> {
    let mut out = vec![]; let mut cur = String::new(); let mut q = false; let mut esc = false;
    for c in l.chars() {
        if esc { cur.push(c); esc = false; continue }
        match c { '\\' => { cur.push(c); esc = true } '"' => { cur.push(c); q = !q } ' ' if !q => { if !cur.is_empty() { out.push(std::mem::take(&mut cur)); } } _ => cur.push(c) }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}
/// The lines of a text in line protocol (points to write), or None when it is a query. `INSERT <point>` (the v1
/// shell's) counts too.
fn line_protocol(text: &str) -> Option<Vec<String>> {
    const WORDS: [&str; 17] = ["SELECT", "SHOW", "EXPLAIN", "DELETE", "DROP", "CREATE", "ALTER", "WITH", "GRANT", "REVOKE", "KILL", "SET", "USE", "DESCRIBE", "FROM", "IMPORT", "VALUES"];
    let mut lines = vec![];
    for l in text.lines() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') || l.starts_with("--") { continue }
        let l = if l.len() > 7 && l.is_char_boundary(7) && l[..7].eq_ignore_ascii_case("insert ") { l[7..].trim() } else { l };
        let p = lp_parts(l);
        if p.len() < 2 || p.len() > 3 { return None }
        let first = p[0].split(',').next().unwrap_or("").to_uppercase();
        if WORDS.contains(&first.as_str()) || p[0].contains('(') || p[0].contains("|>") { return None }
        // tags: k=v each; fields: k=v each; a time: digits
        if p[0].split(',').skip(1).any(|t| !t.contains('=')) { return None }
        if !p[1].contains('=') || p[1].starts_with('=') { return None }
        if p.len() == 3 && !p[2].chars().all(|c| c.is_ascii_digit() || c == '-') { return None }
        lines.push(l.to_string());
    }
    (!lines.is_empty()).then_some(lines)
}
/// Escaping per the line-protocol rules: a measurement's commas and spaces; a tag key, tag value or field key's
/// commas, equals signs and spaces.
fn esc_meas(s: &str) -> String { s.replace('\\', "\\\\").replace(',', "\\,").replace(' ', "\\ ") }
fn esc_key(s: &str) -> String { s.replace('\\', "\\\\").replace(',', "\\,").replace('=', "\\=").replace(' ', "\\ ") }
/// One point from {"tags": {…}, "fields": {…}, "time": RFC 3339 or nanoseconds}.
fn point_line(m: &str, v: &Map<String, Value>) -> Result<String, String> {
    let mut line = esc_meas(m);
    if let Some(t) = v.get("tags").and_then(|t| t.as_object()) {
        let mut tags: Vec<(&String, &Value)> = t.iter().filter(|(_, x)| !x.is_null()).collect();
        tags.sort_by(|a, b| a.0.cmp(b.0));
        for (k, x) in tags { let s = match x { Value::String(s) => s.clone(), x => x.to_string() }; if s.is_empty() { continue } line.push_str(&format!(",{}={}", esc_key(k), esc_key(&s))); }
    }
    let fields = v.get("fields").and_then(|f| f.as_object()).filter(|f| f.values().any(|x| !x.is_null())).ok_or("A point needs at least one field (values {\"fields\": {\"name\": value}})")?;
    let fs: Vec<String> = fields.iter().filter(|(_, x)| !x.is_null()).map(|(k, x)| {
        let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
        let val = match x {
            Value::Number(n) if n.is_i64() || n.is_u64() => format!("{n}i"),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            Value::String(s) => quote(s),
            x => quote(&x.to_string()),
        };
        format!("{}={val}", esc_key(k))
    }).collect();
    line.push(' '); line.push_str(&fs.join(","));
    match v.get("time") {
        None | Some(Value::Null) => {}
        Some(Value::Number(n)) => line.push_str(&format!(" {n}")),
        Some(Value::String(s)) if s.trim().is_empty() => {}
        Some(Value::String(s)) if digits(s.trim()) => line.push_str(&format!(" {}", s.trim())),
        Some(Value::String(s)) => { let t: jiff::Timestamp = s.trim().parse().map_err(|e| format!("Not a time in RFC 3339 ({s}): {e}"))?; line.push_str(&format!(" {}", t.as_nanosecond())); }
        Some(x) => return Err(format!("Not a time: {x}")),
    }
    Ok(line)
}

/// What a text does: Read (SELECT, SHOW, EXPLAIN, Flux without to()), Write (points in line protocol: verb "WRITE";
/// INSERT, DELETE, SELECT … INTO, Flux with to()), Schema (DROP, CREATE, ALTER). `no_where`: a DELETE or DROP SERIES
/// with no WHERE.
/// (review 0.14.0) Flux that may write or reach out: the names `to` / `wideTo` anywhere outside strings and comments
/// (piped, called, or given another name), or an import of a package that is not plainly a reading one (http, sql,
/// experimental, mqtt, slack…).
pub fn flux_writes(t: &str) -> bool {
    const READ_IMPORTS: &[&str] = &["strings", "math", "date", "regexp", "array", "dict", "timezone", "types", "join", "interpolate", "universe", "influxdata/influxdb/schema", "influxdata/influxdb/v1", "influxdata/influxdb/monitor"];
    let c: Vec<char> = t.chars().collect(); let mut i = 0; let mut words: Vec<String> = vec![]; let mut imports: Vec<String> = vec![];
    while i < c.len() {
        match c[i] {
            '"' => { let st = i + 1; i += 1; while i < c.len() && c[i] != '"' { if c[i] == '\\' { i += 1; } i += 1; } let lit: String = c[st..i.min(c.len())].iter().collect(); if words.last().map(String::as_str) == Some("import") { imports.push(lit); } i += 1; }
            '/' if c.get(i + 1) == Some(&'/') => { while i < c.len() && c[i] != '\n' { i += 1; } }
            x if x.is_alphanumeric() || x == '_' => { let st = i; while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') { i += 1; } words.push(c[st..i].iter().collect()); }
            _ => i += 1,
        }
    }
    words.iter().any(|w| w == "to" || w == "wideTo") || imports.iter().any(|m| !READ_IMPORTS.contains(&m.as_str()))
}
pub fn classify(text: &str) -> Statement {
    let body = directives(text).2;
    let t = body.trim();
    if line_protocol(t).is_some() { return Statement { text: text.to_string(), kind: Kind::Write, verb: "WRITE".into(), no_where: false } }
    if is_flux(t) {
        let writes = flux_writes(t);
        return Statement { text: text.to_string(), kind: if writes { Kind::Write } else { Kind::Read }, verb: "FLUX".into(), no_where: false }
    }
    let mut st = super::safety::classify(t);
    st.text = text.to_string();
    let u: Vec<String> = t.split_whitespace().map(|w| w.to_uppercase()).collect();
    let has_where = u.iter().any(|w| w == "WHERE");
    // SELECT … INTO another measurement writes
    if st.verb == "SELECT" && u.iter().any(|w| w == "INTO") { st.kind = Kind::Write; }
    if st.verb == "DELETE" { st.no_where = !has_where; }
    if st.verb == "DROP" && u.get(1).map(String::as_str) == Some("SERIES") { st.no_where = !has_where; }
    st
}

#[cfg(test)]
mod tests {
    use super::super::web::fake::Fake;
    use super::*;

    #[test]
    fn flux_that_writes_in_any_spelling_is_a_change() {
        for t in ["from(bucket: \"b\") |> range(start: -1h) |> to(bucket: \"c\")", "to(tables: from(bucket: \"b\") |> range(start: -1h), bucket: \"c\")", "w = to\nfrom(bucket: \"b\") |> range(start: -1h) |> w(bucket: \"c\")",
            "import \"http\"\nfrom(bucket: \"b\") |> range(start: -1h) |> map(fn: (r) => ({r with x: http.post(url: \"https://x\")}))", "import \"experimental\"\nfrom(bucket: \"b\") |> range(start: -1h) |> experimental.to(bucket: \"c\")"] {
            assert_eq!(classify(t).kind, Kind::Write, "{t}");
        }
        for t in ["from(bucket: \"b\") |> range(start: -1h) |> filter(fn: (r) => r._measurement == \"to\")", "import \"influxdata/influxdb/schema\"\nschema.measurements(bucket: \"b\")", "from(bucket: \"b\") |> range(start: -1h) // |> to(bucket: \"c\")"] {
            assert_eq!(classify(t).kind, Kind::Read, "{t}");
        }
    }

    fn cfg(addr: &str, user: &str, db: &str) -> DbConn {
        serde_json::from_value(json!({ "id": "t-influx", "name": "influx", "engine": "influxdb", "host": addr, "user": user, "database": db })).unwrap()
    }
    async fn v1() -> Fake { let f = Fake::start().await; f.add("GET", "/ping", None, 204, "text/plain", vec![("X-Influxdb-Version", "1.8.10")], ""); f }
    async fn v2() -> Fake { let f = Fake::start().await; f.add("GET", "/ping", None, 204, "text/plain", vec![("X-Influxdb-Version", "v2.7.11")], ""); f }
    async fn v3() -> Fake {
        let f = Fake::start().await;
        f.add("GET", "/ping", None, 401, "text/plain", vec![], "");
        f.add("GET", "/ping", Some(Box::new(|r| r.header("authorization") == Some("Bearer tok3"))), 200, "application/json", vec![("x-influxdb-version", "3.8.0"), ("x-influxdb-build", "Core")], r#"{"version":"3.8.0"}"#);
        f
    }
    async fn open(f: &Fake, user: &str, db: &str, pass: &str) -> Influx { Influx::connect(&cfg(&f.addr, user, db), "127.0.0.1", f.port, pass).await.unwrap() }

    #[tokio::test]
    async fn the_version_is_found_and_each_gets_its_own_auth() {
        let f = v1().await; let d = open(&f, "admin", "", "pw").await;
        assert_eq!(d.ver, 1); assert!(d.web.headers[0].1.starts_with("Basic "), "v1: basic auth with the user");
        let f = v2().await; f.on("GET", "/api/v2/orgs", 200, r#"{"orgs":[{"name":"acme"}]}"#);
        let d = open(&f, "", "", "tok2").await;
        assert_eq!((d.ver, d.org.as_str()), (2, "acme"), "v2, its organization found from the token");
        assert_eq!(d.web.headers[0].1, "Token tok2");
        let f = v3().await; let d = open(&f, "", "", "tok3").await;
        assert_eq!(d.ver, 3); assert_eq!(d.web.headers[0].1, "Bearer tok3"); assert!(d.version.contains("Core"));
        // a refused token, said plainly and never shown
        let f = v3().await; let e = Influx::connect(&cfg(&f.addr, "", ""), "127.0.0.1", f.port, "wrong").await.err().unwrap();
        assert!(e.contains("refused") && !e.contains("wrong"), "{e}");
        // nothing answering
        let e = Influx::connect(&cfg("http://127.0.0.1:1", "", ""), "127.0.0.1", 1, "x").await.err().unwrap();
        assert!(e.contains("Nothing answered"), "{e}");
    }

    #[tokio::test]
    async fn databases_per_version() {
        let f = v1().await;
        f.on_if("GET", "/query", |r| r.query("q").as_deref() == Some("SHOW DATABASES"), 200, r#"{"results":[{"statement_id":0,"series":[{"name":"databases","columns":["name"],"values":[["_internal"],["telegraf"],["app"]]}]}]}"#);
        assert_eq!(open(&f, "", "", "").await.databases().await.unwrap(), vec!["app", "telegraf"]);
        let f = v2().await;
        f.on_if("GET", "/api/v2/buckets", |r| r.query("org").as_deref() == Some("acme"), 200, r#"{"buckets":[{"name":"_monitoring","type":"system"},{"name":"metrics","type":"user"}]}"#);
        assert_eq!(open(&f, "acme", "", "t").await.databases().await.unwrap(), vec!["metrics"]);
        let f = v3().await;
        f.on("GET", "/api/v3/configure/database", 200, r#"[{"iox::database":"_internal"},{"iox::database":"sensors"}]"#);
        assert_eq!(open(&f, "", "", "tok3").await.databases().await.unwrap(), vec!["sensors"]);
        assert_eq!(f.last("GET", "/api/v3/configure/database").unwrap().query("format").as_deref(), Some("json"));
        // the first error says the version
        let f = v2().await; f.on("GET", "/api/v2/buckets", 401, r#"{"code":"unauthorized","message":"unauthorized access"}"#);
        let e = open(&f, "acme", "", "secret-token").await.databases().await.err().unwrap();
        assert!(e.contains("InfluxDB 2.7.11") && e.contains("refused") && !e.contains("secret-token"), "{e}");
    }

    #[tokio::test]
    async fn measurements_and_describe() {
        let f = v3().await;
        f.on_if("POST", "/api/v3/query_sql", |r| r.json()["q"] == "SHOW TABLES" && r.json()["db"] == "sensors", 200,
            r#"[{"table_catalog":"public","table_schema":"iox","table_name":"cpu","table_type":"BASE TABLE"},{"table_catalog":"public","table_schema":"system","table_name":"queries","table_type":"BASE TABLE"}]"#);
        f.on_if("POST", "/api/v3/query_sql", |r| r.json()["q"].as_str().unwrap_or("").contains("information_schema.columns"), 200,
            r#"[{"column_name":"host","data_type":"Dictionary(Int32, Utf8)"},{"column_name":"time","data_type":"Timestamp(Nanosecond, None)"},{"column_name":"usage","data_type":"Float64"},{"column_name":"n","data_type":"Int64"}]"#);
        let mut d = open(&f, "", "", "tok3").await;
        let t = d.tables("sensors").await.unwrap();
        assert_eq!(t.iter().map(|x| (x.name.as_str(), x.kind.as_str())).collect::<Vec<_>>(), vec![("cpu", "measurement")]);
        let ds = d.describe("sensors", "cpu").await.unwrap();
        let c: Vec<(&str, &str, &str, &str)> = ds.columns.iter().map(|c| (c.name.as_str(), c.ty.as_str(), c.key.as_str(), c.extra.as_str())).collect();
        assert_eq!(c, vec![("time", "timestamp", "PRI", ""), ("host", "string", "", "tag"), ("usage", "float", "", "field"), ("n", "integer", "", "field")]);
        assert!(ds.ddl.contains("3.8.0"));
        // v1: InfluxQL
        let f = v1().await;
        f.on_if("GET", "/query", |r| r.query("q").as_deref() == Some("SHOW MEASUREMENTS") && r.query("db").as_deref() == Some("telegraf"), 200, r#"{"results":[{"series":[{"name":"measurements","columns":["name"],"values":[["cpu"],["mem"]]}]}]}"#);
        f.on_if("GET", "/query", |r| r.query("q").as_deref() == Some("SHOW TAG KEYS FROM \"cpu\""), 200, r#"{"results":[{"series":[{"name":"cpu","columns":["tagKey"],"values":[["host"],["region"]]}]}]}"#);
        f.on_if("GET", "/query", |r| r.query("q").as_deref() == Some("SHOW FIELD KEYS FROM \"cpu\""), 200, r#"{"results":[{"series":[{"name":"cpu","columns":["fieldKey","fieldType"],"values":[["usage","float"]]}]}]}"#);
        let mut d = open(&f, "", "", "").await;
        assert_eq!(d.tables("telegraf").await.unwrap().len(), 2);
        let ds = d.describe("telegraf", "cpu").await.unwrap();
        assert_eq!(ds.columns.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["time", "host", "region", "usage"]);
        assert_eq!(ds.columns[3].extra, "field");
        // v2 with no DBRP mapping: Flux's schema functions
        let f = v2().await;
        f.on("GET", "/query", 404, r#"{"code":"not found","message":"no dbrp mapping found for database \"b\""}"#);
        f.on_if("POST", "/api/v2/query", |r| r.json()["query"].as_str().unwrap_or("").contains("schema.measurements(bucket: \"b\")") && r.query("org").as_deref() == Some("acme"), 200,
            "#datatype,string,long,string\n#group,false,false,false\n#default,_result,,\n,result,table,_value\n,,0,cpu\n,,0,disk\n\n");
        let t = open(&f, "acme", "", "t").await.tables("b").await.unwrap();
        assert_eq!(t.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["cpu", "disk"]);
    }

    #[test]
    fn the_time_range_in_each_language() {
        assert_eq!(where_of("$range(1765000000,1765003600)", Lang::Sql), " WHERE time >= to_timestamp(1765000000) AND time <= to_timestamp(1765003600)");
        assert_eq!(where_of("$range(-3600,now)", Lang::Sql), " WHERE time >= now() - INTERVAL '3600 seconds' AND time <= now()");
        assert_eq!(where_of("$range(-3600,now)", Lang::InfluxQl), " WHERE time >= now() - 3600s AND time <= now()");
        assert_eq!(where_of("$range(1765000000,1765003600) and host = 'a'", Lang::InfluxQl), " WHERE time >= 1765000000s AND time <= 1765003600s AND (host = 'a')");
        assert_eq!(where_of("host = 'a' AND $range(-60,now)", Lang::InfluxQl), " WHERE time >= now() - 60s AND time <= now() AND (host = 'a')");
        assert_eq!(where_of("host = 'a'", Lang::Sql), " WHERE host = 'a'");
        assert_eq!(where_of("", Lang::Sql), "");
        assert_eq!((flux_time(Some("-3600"), true), flux_time(Some("1765000000"), true), flux_time(Some("now"), false), flux_time(None, true)), ("-3600s".into(), "1765000000".into(), "now()".into(), "-30d".into()));
    }

    #[tokio::test]
    async fn pages_with_a_time_range() {
        let f = v3().await;
        f.on("POST", "/api/v3/query_sql", 200, r#"[{"host":"a","time":"2024-02-02T12:00:00","usage":1.5},{"host":"b","time":"2024-02-02T11:00:00"}]"#);
        let mut d = open(&f, "", "", "tok3").await;
        let r = d.page("sensors", "cpu", "$range(1700000000,now) AND host = 'a'", None, 0, 1).await.unwrap();
        let q = f.last("POST", "/api/v3/query_sql").unwrap().json()["q"].as_str().unwrap().to_string();
        assert_eq!(q, "SELECT * FROM \"cpu\" WHERE time >= to_timestamp(1700000000) AND time <= now() AND (host = 'a') ORDER BY time DESC LIMIT 2 OFFSET 0");
        assert_eq!((r.cols[0].name.as_str(), r.cols[0].ty.as_str()), ("time", "timestamp"), "time first: the chart uses it");
        assert_eq!(r.rows[0][0].as_deref(), Some("2024-02-02T12:00:00Z"), "RFC 3339 in UTC");
        assert!(r.more && r.rows.len() == 1);
        assert!(r.cols.iter().any(|c| c.name == "usage" && c.ty == "float"), "a column missing in a row is still a column");
        d.page("sensors", "cpu", "$range(-3600,now)", Some(("usage", false)), 50, 10).await.unwrap();
        assert_eq!(f.last("POST", "/api/v3/query_sql").unwrap().json()["q"], "SELECT * FROM \"cpu\" WHERE time >= now() - INTERVAL '3600 seconds' AND time <= now() ORDER BY \"usage\" ASC LIMIT 11 OFFSET 50");
        // v1 InfluxQL
        let f = v1().await;
        f.on("GET", "/query", 200, r#"{"results":[{"series":[{"name":"cpu","columns":["time","host","usage"],"values":[["2024-02-02T12:00:00Z","a",1.5]]}]}]}"#);
        let mut d = open(&f, "", "", "").await;
        let r = d.page("telegraf", "cpu", "$range(1700000000,1700003600)", None, 20, 10).await.unwrap();
        assert_eq!(f.last("GET", "/query").unwrap().query("q").unwrap(), "SELECT * FROM \"cpu\" WHERE time >= 1700000000s AND time <= 1700003600s ORDER BY time DESC LIMIT 11 OFFSET 20");
        assert_eq!(r.rows[0], vec![Some("2024-02-02T12:00:00Z".into()), Some("a".into()), Some("1.5".into())]);
        assert!(!r.more);
        d.page("telegraf", "cpu", "$range(-86400,now)", None, 0, 10).await.unwrap();
        assert_eq!(f.last("GET", "/query").unwrap().query("q").unwrap(), "SELECT * FROM \"cpu\" WHERE time >= now() - 86400s AND time <= now() ORDER BY time DESC LIMIT 11 OFFSET 0");
        // counts
        f.on_if("GET", "/query", |r| r.query("q").unwrap_or_default().starts_with("SELECT COUNT(*)"), 200, r#"{"results":[{"series":[{"name":"cpu","columns":["time","count_usage","count_idle"],"values":[["1970-01-01T00:00:00Z",40,42]]}]}]}"#);
        assert_eq!(d.count("telegraf", "cpu", "").await.unwrap(), 42);
    }

    #[tokio::test]
    async fn run_takes_sql_influxql_and_flux() {
        let f = v3().await;
        f.on("POST", "/api/v3/query_sql", 200, r#"[{"n":1}]"#);
        f.on("POST", "/api/v3/query_influxql", 200, r#"[{"iox::measurement":"measurements","name":"cpu"}]"#);
        let mut d = open(&f, "", "sensors", "tok3").await;
        d.run("SELECT * FROM cpu", 100, 0).await.unwrap();
        let q = f.last("POST", "/api/v3/query_sql").unwrap().json();
        assert_eq!((q["db"].as_str(), q["q"].as_str()), (Some("sensors"), Some("SELECT * FROM cpu LIMIT 101")), "the default database; capped");
        let r = d.run("SHOW MEASUREMENTS", 100, 0).await.unwrap();
        assert_eq!(r.rows[0][1].as_deref(), Some("cpu"));
        d.run("SELECT mean(usage) FROM cpu WHERE time > now() - 1h GROUP BY time(5m)", 100, 0).await.unwrap();
        assert!(f.last("POST", "/api/v3/query_influxql").unwrap().json()["q"].as_str().unwrap().contains("now() - 1h"), "durations mean InfluxQL");
        d.run("-- db: other\n-- influxql\nSELECT * FROM cpu LIMIT 1", 100, 0).await.unwrap();
        assert_eq!(f.last("POST", "/api/v3/query_influxql").unwrap().json()["db"], "other");
        // v2 Flux: annotated CSV with two tables
        let f = v2().await;
        let csv = "#group,false,false,true,false,false\r\n#datatype,string,long,string,dateTime:RFC3339,double\r\n#default,_result,,,,\r\n,result,table,host,_time,_value\r\n,,0,a,2024-01-01T00:00:00Z,1.5\r\n,,1,b,2024-01-01T00:00:00Z,2\r\n\r\n";
        f.on_if("POST", "/api/v2/query", |r| r.json()["type"] == "flux" && r.json()["dialect"]["annotations"].is_array(), 200, csv);
        let mut d = open(&f, "acme", "", "t").await;
        let r = d.run("from(bucket: \"b\") |> range(start: -1h)", 100, 0).await.unwrap();
        assert_eq!(r.cols.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["_time", "table", "host", "_value"]);
        assert_eq!((r.cols[0].ty.as_str(), r.cols[3].ty.as_str()), ("timestamp", "float"));
        assert_eq!(r.rows.len(), 2); assert_eq!(r.rows[1][1].as_deref(), Some("1"));
        // a Flux error in the CSV
        f.on("POST", "/api/v2/query", 200, "#datatype,string,string\n#group,true,true\n#default,,\n,error,reference\n,bad thing happened,897\n");
        assert!(d.run("from(bucket:\"b\") |> range(start: -1h)", 10, 0).await.err().unwrap().contains("bad thing happened"));
    }

    #[test]
    fn line_protocol_is_recognised_and_escaped() {
        assert_eq!(line_protocol("cpu,host=a usage=1 1700000000000000000\nmem free=2i").unwrap().len(), 2);
        assert!(line_protocol("weather,location=us\\ midwest temperature=\"too hot\"").is_some(), "escaped spaces and quoted strings");
        assert!(line_protocol("SELECT a=1 FROM m").is_none());
        assert!(line_protocol("SELECT * FROM cpu").is_none());
        assert!(line_protocol("from(bucket: \"b\") |> range(start: -1h)").is_none());
        assert!(line_protocol("INSERT cpu value=1").is_some());
        let v: Map<String, Value> = serde_json::from_value(json!({"tags": {"host name": "a,b", "z": "1=2"}, "fields": {"temp": 21.5, "n": 3, "ok": true, "note": "say \"hi\""}, "time": "2024-01-01T00:00:00Z"})).unwrap();
        assert_eq!(point_line("my cpu,x", &v).unwrap(), "my\\ cpu\\,x,host\\ name=a\\,b,z=1\\=2 temp=21.5,n=3i,ok=true,note=\"say \\\"hi\\\"\" 1704067200000000000");
        assert!(point_line("m", &Map::new()).is_err(), "a point needs a field");
    }

    #[tokio::test]
    async fn points_are_written_per_version() {
        let f = v2().await; f.on("POST", "/api/v2/write", 204, "");
        let mut d = open(&f, "acme", "metrics", "tok2").await;
        let r = d.run("cpu,host=a usage=1\ncpu,host=b usage=2", 10, 0).await.unwrap();
        assert_eq!(r.affected, 2);
        let w = f.last("POST", "/api/v2/write").unwrap();
        assert_eq!((w.query("org").as_deref(), w.query("bucket").as_deref(), w.header("authorization")), (Some("acme"), Some("metrics"), Some("Token tok2")));
        assert_eq!(w.body, "cpu,host=a usage=1\ncpu,host=b usage=2");
        let f = v3().await; f.on("POST", "/api/v3/write_lp", 204, "");
        let mut d = open(&f, "", "sensors", "tok3").await;
        let c = Change { op: "save".into(), key: None, values: serde_json::from_value(json!({"tags": {"host": "a b"}, "fields": {"v": 1}, "time": "1700000000000000000"})).unwrap() };
        assert_eq!(d.change("sensors", "cpu", &c).await.unwrap(), 1);
        let w = f.last("POST", "/api/v3/write_lp").unwrap();
        assert_eq!((w.query("db").as_deref(), w.query("precision").as_deref(), w.body.as_str()), (Some("sensors"), Some("nanosecond"), "cpu,host=a\\ b v=1i 1700000000000000000"));
        assert_eq!(w.header("authorization"), Some("Bearer tok3"));
        let e = d.change("sensors", "cpu", &Change { op: "delete".into(), key: Some("x".into()), ..Default::default() }).await.err().unwrap();
        assert!(e.contains("keeps points as written"));
        let f = v1().await; f.on("POST", "/write", 204, "");
        let mut d = open(&f, "u", "telegraf", "p4ss").await;
        d.run("-- db: other\ncpu value=1", 10, 0).await.unwrap();
        assert_eq!(f.last("POST", "/write").unwrap().query("db").as_deref(), Some("other"));
        // an error keeps the server's words, never the password
        f.on("POST", "/write", 400, r#"{"error":"unable to parse 'cpu value=x': invalid boolean"}"#);
        let e = d.run("cpu value=x", 10, 0).await.err().unwrap();
        assert!(e.contains("unable to parse") && !e.contains("p4ss"), "{e}");
    }

    #[test]
    fn statements_are_classified() {
        let k = |t: &str| { let s = classify(t); (s.kind, s.verb, s.no_where) };
        assert_eq!(k("cpu,host=a usage=1\ncpu,host=b usage=2"), (Kind::Write, "WRITE".into(), false));
        assert_eq!(k("SELECT * FROM cpu").0, Kind::Read);
        assert_eq!(k("SHOW MEASUREMENTS").0, Kind::Read);
        assert_eq!(k("EXPLAIN SELECT * FROM cpu").0, Kind::Read);
        assert_eq!(k("from(bucket: \"b\") |> range(start: -1h)").0, Kind::Read);
        assert_eq!(k("from(bucket: \"b\") |> range(start: -1h) |> to(bucket: \"c\")").0, Kind::Write);
        assert_eq!(k("SELECT * INTO cpu_copy FROM cpu").0, Kind::Write);
        assert_eq!(k("DELETE FROM cpu"), (Kind::Write, "DELETE".into(), true));
        assert_eq!(k("DELETE FROM cpu WHERE time < now() - 1d").2, false);
        assert_eq!(k("DROP SERIES FROM cpu"), (Kind::Schema, "DROP".into(), true));
        assert_eq!(k("DROP MEASUREMENT cpu").0, Kind::Schema);
        assert_eq!(k("CREATE DATABASE x").0, Kind::Schema);
        assert_eq!(k("-- db: x\nSELECT 1").0, Kind::Read);
    }

    #[tokio::test]
    async fn claude_reads_only_reads() {
        let f = v1().await;
        f.on("GET", "/query", 200, r#"{"results":[{"series":[{"name":"cpu","columns":["time","v"],"values":[["2024-01-01T00:00:00Z",1]]}]}]}"#);
        let mut d = open(&f, "", "telegraf", "").await;
        assert!(d.read("SELECT * FROM cpu", 10, 5).await.is_ok());
        assert_eq!(f.last("GET", "/query").unwrap().query("q").as_deref(), Some("SELECT * FROM cpu LIMIT 11"), "a read goes by GET (the server refuses changes there), capped");
        assert_eq!(d.read("DROP MEASUREMENT cpu", 10, 5).await.err().unwrap(), "Not a read (DROP): it needs permission to change data");
        assert_eq!(d.read("cpu v=1", 10, 5).await.err().unwrap(), "Not a read (WRITE): it needs permission to change data");
        assert!(d.read("SELECT * FROM cpu; DROP MEASUREMENT cpu", 10, 5).await.is_err());
    }

    #[tokio::test]
    async fn explain_per_version() {
        let f = v3().await;
        f.on("POST", "/api/v3/query_sql", 200, r#"[{"plan_type":"logical_plan","plan":"TableScan: cpu"},{"plan_type":"physical_plan","plan":"ParquetExec"}]"#);
        let mut d = open(&f, "", "sensors", "tok3").await;
        let p = d.explain("SELECT * FROM cpu").await.unwrap();
        assert!(p.contains("TableScan: cpu") && p.contains("ParquetExec"));
        assert_eq!(f.last("POST", "/api/v3/query_sql").unwrap().json()["q"], "EXPLAIN SELECT * FROM cpu");
        assert!(d.explain("cpu v=1").await.is_err());
    }
}
