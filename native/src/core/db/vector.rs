//! (0.14.0) Vector databases over their HTTP APIs: Qdrant, Chroma, Weaviate, Milvus, Pinecone, shown the way their
//! own consoles do (Qdrant's dashboard, Weaviate's console, Attu, Pinecone's console): collections with their record
//! counts and settings, records with their metadata (a vector shown by its first values), the database's own metadata
//! filter, a similarity search with scores, and create / edit / delete. The console takes Tern's vector commands, the
//! same for all five (`search`, `get`, `upsert`, `delete`…), and each database's own HTTP API (`GET /path`).
//!
//! The APIs followed (checked 2026-12):
//! - Qdrant 1.x REST: https://api.qdrant.tech/api-reference (collections, points/scroll, points/count,
//!   points/query, points?wait=true, points/delete, points/payload, points/payload/delete); header `api-key`.
//! - Chroma 1.x API v2: https://docs.trychroma.com/reference and its server's routes
//!   (rust/frontend/src/server.rs): /api/v2/auth/identity, /api/v2/tenants/{t}/databases,
//!   …/databases/{db}/collections[/{name}] (by name), …/collections/{id}/get|count|query|upsert|update|delete
//!   (by id); headers `x-chroma-token` and `Authorization: Bearer`.
//! - Weaviate 1.x: https://weaviate.io/developers/weaviate/api/rest (/v1/schema, /v1/objects, /v1/batch/objects) and
//!   https://weaviate.io/developers/weaviate/api/graphql (Get, Aggregate, nearVector, nearText, where);
//!   `Authorization: Bearer <key>`.
//! - Milvus RESTful v2 (2.5 / 2.6): https://milvus.io/api-reference/restful/v2.6.x/ (/v2/vectordb/databases/list,
//!   collections/list|describe|get_stats|create|drop|load, entities/query|get|search|upsert|delete);
//!   `Authorization: Bearer <api key | user:password>`; errors as {"code": ≠0, "message"} with status 200.
//! - Pinecone API 2026-10: https://docs.pinecone.io/reference/api/2026-10/ (control plane GET/POST /indexes,
//!   GET/DELETE /indexes/{name}; data plane on each index's host: /describe_index_stats, GET /vectors/list,
//!   GET /vectors/fetch, POST /vectors/fetch_by_metadata, /query, /vectors/upsert, /vectors/update, /vectors/delete,
//!   /records/namespaces/{ns}/search); headers `Api-Key` and `X-Pinecone-API-Version: 2026-10`.
//! - Embeddings (text → vector): the OpenAI-compatible POST <url>/embeddings {model, input} (OpenAI, Ollama's /v1,
//!   LM Studio…).
use super::config::{DbConn, Engine};
use super::driver::{Change, Col, Column, Describe, Index, Rows, Search, TableInfo};
use super::safety::{Kind, Statement};
use super::web::Web;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// Pinecone's API version (a stable one: supported for at least 12 months).
const PINECONE_API: &str = "2026-10";
const TEXT_NEEDS: &str = "Text search needs an embedding model: set one in this connection (Edit → Embedding), or search by a record's id or a vector";
/// Records read at most to reach a page (Qdrant's scroll, Pinecone's list).
const MAX_SCAN: u64 = 10_000;

/// A record as the five see it: its id (a number or text, as the database keeps it), metadata, Chroma's document, the
/// vector, and a search's score.
#[derive(Clone, Debug, Default)]
struct Rec { id: Value, meta: Map<String, Value>, doc: Option<String>, vector: Option<Vec<f64>>, score: Option<f64> }

/// Milvus' schema of a collection, kept: the primary key field (and whether it is a number), the vector field.
#[derive(Clone, Debug, Default)]
struct MvSchema { pk: String, pk_int: bool, vec: String }
/// Weaviate's class, kept: what GraphQL can select, and its vectorizer ("none": vectors given by you).
#[derive(Clone, Debug, Default)]
struct WvClass { select: Vec<String>, vectorizer: String }

pub struct Vector {
    eng: Engine,
    web: Web,
    cfg: DbConn,
    /// Pinecone: each index's data plane (its own host)
    planes: HashMap<String, Web>,
    /// Pinecone: indexes with an integrated embedding model
    pine_embed: HashMap<String, bool>,
    /// Chroma: the tenant, and each collection's id by (database, name)
    tenant: String,
    chroma_ids: HashMap<(String, String), String>,
    milvus: HashMap<(String, String), MvSchema>,
    weaviate: HashMap<String, WvClass>,
    /// Qdrant: a collection's vector name when it has named vectors
    qdrant_named: HashMap<String, Option<String>>,
    /// the console's database: the last one browsed
    cur_db: String,
}

fn enc(s: &str) -> String { super::influx::enc(s) }
fn uuid() -> String {
    let mut b: [u8; 16] = rand::random();
    b[6] = (b[6] & 0x0f) | 0x40; b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}
/// An id as text (the grid's key column).
fn id_text(v: &Value) -> String { match v { Value::String(s) => s.clone(), Value::Null => String::new(), x => x.to_string() } }
fn floats(v: &Value) -> Option<Vec<f64>> { v.as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).collect()) }
/// The JSON filter typed in the grid (empty: none).
fn json_filter(f: &str, what: &str) -> Result<Option<Value>, String> {
    let t = f.trim();
    if t.is_empty() { return Ok(None) }
    let v: Value = serde_json::from_str(t).map_err(|e| format!("The filter is {what} as JSON ({e})"))?;
    Ok(if v.as_object().is_some_and(|o| o.is_empty()) { None } else { Some(v) })
}
fn json_type(x: &Value) -> &'static str { match x { Value::Null => "null", Value::Bool(_) => "bool", Value::Number(n) => if n.is_f64() { "float" } else { "int" }, Value::String(_) => "string", Value::Array(_) => "array", Value::Object(_) => "object" } }
fn cell(v: &Value) -> Option<String> { match v { Value::Null => None, Value::String(s) => Some(s.clone()), x => Some(x.to_string()) } }
/// A vector as the grid shows it: its size and first three values.
fn preview(v: &[f64]) -> String {
    format!("[{}] {}{}", v.len(), v.iter().take(3).map(|x| format!("{x:.3}")).collect::<Vec<_>>().join(", "), if v.len() > 3 { " …" } else { "" })
}
/// Pinecone's index host as an address.
fn https(h: &str) -> String { if h.contains("://") { h.to_string() } else { format!("https://{h}") } }

impl Vector {
    pub async fn connect(cfg: &DbConn, host: &str, port: u16, pass: &str) -> Result<Vector, String> {
        let eng = cfg.engine;
        let key = pass.trim();
        let mut headers: Vec<(String, String)> = vec![];
        let addr = if cfg.host.trim().is_empty() && eng == Engine::Pinecone { "https://api.pinecone.io".to_string() } else { cfg.host.trim().to_string() };
        match eng {
            Engine::Qdrant => if !key.is_empty() { headers.push(("api-key".into(), key.into())) },
            Engine::Chroma => if !key.is_empty() { headers.push(("x-chroma-token".into(), key.into())); headers.push(("Authorization".into(), format!("Bearer {key}"))); },
            Engine::Weaviate => if !key.is_empty() { headers.push(("Authorization".into(), format!("Bearer {key}"))) },
            Engine::Milvus => { let t = if !cfg.user.trim().is_empty() { format!("{}:{key}", cfg.user.trim()) } else { key.to_string() }; if !t.is_empty() && t != ":" { headers.push(("Authorization".into(), format!("Bearer {t}"))) } }
            Engine::Pinecone => { headers.push(("Api-Key".into(), key.into())); headers.push(("X-Pinecone-API-Version".into(), PINECONE_API.into())); }
            _ => return Err(format!("{} is not a vector database", eng.label())),
        }
        // Pinecone's control plane is reached as written (it is a cloud service); the others where service::connect says
        let to = if cfg.host.trim().is_empty() { let (_, h, p, _) = super::web::parse(&addr, 0)?; (h, p) } else { (host.to_string(), port) };
        let web = Web::new(&addr, eng.default_port(), (&to.0, to.1), headers, 30)?;
        let mut me = Vector { eng, web, cfg: cfg.clone(), planes: HashMap::new(), pine_embed: HashMap::new(), tenant: "default_tenant".into(), chroma_ids: HashMap::new(),
            milvus: HashMap::new(), weaviate: HashMap::new(), qdrant_named: HashMap::new(), cur_db: String::new() };
        // a cheap call that needs the key: the server answers, and the key is accepted
        match eng {
            Engine::Qdrant => { me.web.get("/collections").await?; }
            Engine::Chroma => match me.web.get("/api/v2/auth/identity").await {
                Ok(v) => { if let Some(t) = v["tenant"].as_str().filter(|t| !t.is_empty()) { me.tenant = t.to_string(); } }
                Err(e) if e.starts_with("Not found") => return Err("This Chroma has no API v2: Tern needs Chroma 0.6 or newer".into()),
                Err(e) => return Err(e),
            },
            Engine::Weaviate => { me.web.get("/v1/schema").await?; }
            Engine::Milvus => { let db = me.db_name(""); me.mv("/v2/vectordb/collections/list", json!({ "dbName": db })).await?; }
            _ => { me.web.get("/indexes").await?; }
        }
        Ok(me)
    }

    // ---- small helpers ----

    /// The database a call works in: the one given, else the console's, else the connection's.
    fn db_name(&self, db: &str) -> String {
        let d = if !db.is_empty() { db.to_string() } else if !self.cur_db.is_empty() { self.cur_db.clone() } else { self.cfg.database.trim().to_string() };
        match self.eng {
            Engine::Chroma => if d.is_empty() || (d == "default" && self.cfg.database.trim().is_empty()) { "default_database".into() } else { d },
            Engine::Milvus => if d.is_empty() { "default".into() } else { d },
            _ => d,
        }
    }
    /// The word for a record's metadata in this database.
    fn meta_word(&self) -> &'static str { match self.eng { Engine::Qdrant => "payload", Engine::Weaviate => "properties", _ => "metadata" } }
    /// Chroma: collections of a database (/api/v2/tenants/{t}/databases/{db}).
    fn chroma(&self, db: &str) -> String { format!("/api/v2/tenants/{}/databases/{}", enc(&self.tenant), enc(&self.db_name(db))) }
    async fn chroma_id(&mut self, db: &str, coll: &str) -> Result<String, String> {
        let k = (self.db_name(db), coll.to_string());
        if let Some(id) = self.chroma_ids.get(&k) { return Ok(id.clone()) }
        let v = self.web.get(&format!("{}/collections/{}", self.chroma(db), enc(coll))).await?;
        let id = v["id"].as_str().ok_or("Chroma answered without the collection's id")?.to_string();
        self.chroma_ids.insert(k, id.clone());
        Ok(id)
    }
    /// Chroma: a collection's records path.
    async fn chroma_at(&mut self, db: &str, coll: &str, what: &str) -> Result<String, String> { let id = self.chroma_id(db, coll).await?; Ok(format!("{}/collections/{}/{what}", self.chroma(db), id)) }
    /// Milvus: a POST, its {"code", "data", "message"} read (a code other than 0 is an error, with its message).
    async fn mv(&self, path: &str, body: Value) -> Result<Value, String> {
        let v = self.web.post(path, &body).await?;
        let code = v["code"].as_i64().unwrap_or(0);
        if code != 0 && code != 200 {
            let m = v["message"].as_str().unwrap_or("").to_string();
            let l = m.to_lowercase();
            if code == 1800 || l.contains("auth") || l.contains("credential") || l.contains("permission") { return Err(format!("The database refused the API key or token. ({m})")) }
            return Err(format!("Milvus said: {m} (code {code})"))
        }
        Ok(v["data"].clone())
    }
    /// Milvus, loading the collection first when it is not (a query needs it loaded).
    async fn mv_loaded(&self, db: &str, coll: &str, path: &str, body: Value) -> Result<Value, String> {
        match self.mv(path, body.clone()).await {
            Err(e) if e.to_lowercase().contains("not loaded") => { self.mv("/v2/vectordb/collections/load", json!({ "dbName": self.db_name(db), "collectionName": coll })).await?; self.mv(path, body).await }
            r => r,
        }
    }
    async fn mv_schema(&mut self, db: &str, coll: &str) -> Result<MvSchema, String> {
        let k = (self.db_name(db), coll.to_string());
        if let Some(s) = self.milvus.get(&k) { return Ok(s.clone()) }
        let d = self.mv("/v2/vectordb/collections/describe", json!({ "dbName": k.0, "collectionName": coll })).await?;
        let mut s = MvSchema::default();
        for f in d["fields"].as_array().cloned().unwrap_or_default() {
            let ty = f["type"].as_str().unwrap_or("");
            if f["primaryKey"].as_bool() == Some(true) { s.pk = f["name"].as_str().unwrap_or("id").to_string(); s.pk_int = ty.starts_with("Int"); }
            if ty.ends_with("Vector") && s.vec.is_empty() { s.vec = f["name"].as_str().unwrap_or("vector").to_string(); }
        }
        if s.pk.is_empty() { s.pk = "id".into(); s.pk_int = true; }
        if s.vec.is_empty() { s.vec = "vector".into(); }
        self.milvus.insert(k, s.clone());
        Ok(s)
    }
    /// Milvus: `pk in [..]` for some ids.
    fn mv_ids(s: &MvSchema, ids: &[String]) -> String {
        let l: Vec<String> = ids.iter().map(|i| if s.pk_int && i.parse::<i64>().is_ok() { i.clone() } else { serde_json::to_string(i).unwrap_or_default() }).collect();
        format!("{} in [{}]", s.pk, l.join(", "))
    }
    fn mv_rec(s: &MvSchema, o: &Value) -> Rec {
        let mut r = Rec::default();
        for (k, v) in o.as_object().cloned().unwrap_or_default() {
            if k == s.pk { r.id = v } else if k == s.vec { r.vector = floats(&v) } else if k == "distance" || k == "score" { r.score = v.as_f64() }
            else if k == "$meta" { if let Some(m) = v.as_object() { r.meta.extend(m.clone()) } } else { r.meta.insert(k, v); }
        }
        r
    }
    async fn wv_class(&mut self, class: &str) -> Result<WvClass, String> {
        if let Some(c) = self.weaviate.get(class) { return Ok(c.clone()) }
        let v = self.web.get(&format!("/v1/schema/{}", enc(class))).await?;
        let mut c = WvClass { select: vec![], vectorizer: v["vectorizer"].as_str().unwrap_or("none").to_string() };
        for p in v["properties"].as_array().cloned().unwrap_or_default() {
            let n = p["name"].as_str().unwrap_or("").to_string(); let t = p["dataType"][0].as_str().unwrap_or("");
            match t.trim_end_matches("[]") {
                "text" | "string" | "int" | "number" | "boolean" | "date" | "uuid" | "blob" => c.select.push(n),
                "geoCoordinates" => c.select.push(format!("{n} {{ latitude longitude }}")),
                "phoneNumber" => c.select.push(format!("{n} {{ input internationalFormatted }}")),
                _ => {} // references and nested objects need their own selections: shown in the record's JSON only
            }
        }
        // named vectors (vectorConfig): the first one's vectorizer
        if c.vectorizer == "none" { if let Some((_, vc)) = v["vectorConfig"].as_object().and_then(|o| o.iter().next()) { if let Some(n) = vc["vectorizer"].as_object().and_then(|o| o.keys().next()) { c.vectorizer = n.clone(); } } }
        self.weaviate.insert(class.to_string(), c.clone());
        Ok(c)
    }
    /// Weaviate GraphQL; its data, or its first error.
    async fn gql(&self, q: &str) -> Result<Value, String> {
        let v = self.web.post("/v1/graphql", &json!({ "query": q })).await?;
        if let Some(e) = v["errors"].as_array().and_then(|a| a.first()) { return Err(format!("Weaviate said: {}", e["message"].as_str().unwrap_or(&e.to_string()))) }
        Ok(v["data"].clone())
    }
    fn wv_rec(o: &Value) -> Rec {
        let mut r = Rec::default();
        for (k, v) in o.as_object().cloned().unwrap_or_default() {
            if k == "_additional" { r.id = v["id"].clone(); r.vector = floats(&v["vector"]); r.score = v["distance"].as_f64().or(v["certainty"].as_f64()); }
            else { r.meta.insert(k, v); }
        }
        r
    }
    /// Weaviate's Get of a class with some arguments.
    async fn wv_get(&mut self, class: &str, args: &str, extra: &str) -> Result<Vec<Rec>, String> {
        let c = self.wv_class(class).await?;
        let q = format!("{{ Get {{ {class}{} {{ {} _additional {{ id vector {extra} }} }} }} }}", if args.is_empty() { String::new() } else { format!("({args})") }, c.select.join(" "));
        let d = self.gql(&q).await?;
        Ok(d["Get"][class].as_array().cloned().unwrap_or_default().iter().map(Self::wv_rec).collect())
    }
    /// Pinecone: an index's data plane (its host from describe_index), kept.
    async fn plane(&mut self, index: &str) -> Result<Web, String> {
        if let Some(w) = self.planes.get(index) { return Ok(w.clone()) }
        let d = self.web.get(&format!("/indexes/{}", enc(index))).await?;
        let host = d["host"].as_str().filter(|h| !h.is_empty()).ok_or("Pinecone gave no host for this index (is it ready?)")?;
        let addr = https(host);
        let (_, h, p, _) = super::web::parse(&addr, 0)?;
        let w = Web::new(&addr, 0, (&h, p), self.web.headers.clone(), self.web.limit.as_secs())?;
        self.pine_embed.insert(index.to_string(), d["embed"].is_object());
        self.planes.insert(index.to_string(), w.clone());
        Ok(w)
    }
    /// Pinecone's namespace ("" = the default one).
    fn ns(&self) -> String { if self.eng == Engine::Pinecone { self.cfg.database.trim().to_string() } else { String::new() } }
    fn ns_q(&self) -> String { let n = self.ns(); if n.is_empty() { String::new() } else { format!("&namespace={}", enc(&n)) } }
    fn with_ns(&self, mut v: Value) -> Value { let n = self.ns(); if !n.is_empty() { v["namespace"] = json!(n); } v }
    fn pine_rec(o: &Value) -> Rec { Rec { id: o["id"].clone(), meta: o["metadata"].as_object().cloned().unwrap_or_default(), doc: None, vector: floats(&o["values"]), score: o["score"].as_f64() } }
    /// Qdrant: an id as the database keeps it (a number, or a UUID as text).
    fn qid(s: &str) -> Value { s.parse::<u64>().map(|n| json!(n)).unwrap_or_else(|_| json!(s)) }
    fn qdrant_rec(o: &Value) -> Rec {
        let vector = match &o["vector"] { Value::Object(m) => m.values().next().and_then(floats), v => floats(v) };
        Rec { id: o["id"].clone(), meta: o["payload"].as_object().cloned().unwrap_or_default(), doc: None, vector, score: o["score"].as_f64() }
    }
    async fn qdrant_vector_name(&mut self, coll: &str) -> Result<Option<String>, String> {
        if let Some(n) = self.qdrant_named.get(coll) { return Ok(n.clone()) }
        let v = self.web.get(&format!("/collections/{}", enc(coll))).await?;
        let vs = &v["result"]["config"]["params"]["vectors"];
        let n = if vs.get("size").is_some() { None } else { vs.as_object().and_then(|o| o.keys().next().cloned()) };
        self.qdrant_named.insert(coll.to_string(), n.clone());
        Ok(n)
    }
    /// Chroma's get / query answers (parallel arrays; a query's are one level deeper).
    fn chroma_recs(v: &Value, query: bool) -> Vec<Rec> {
        let at = |k: &str| -> Vec<Value> { let a = &v[k]; let a = if query { &a[0] } else { a }; a.as_array().cloned().unwrap_or_default() };
        let (ids, metas, docs, embs, dists) = (at("ids"), at("metadatas"), at("documents"), at("embeddings"), at("distances"));
        ids.iter().enumerate().map(|(i, id)| Rec { id: id.clone(), meta: metas.get(i).and_then(|m| m.as_object()).cloned().unwrap_or_default(), doc: docs.get(i).and_then(|d| d.as_str()).map(str::to_string),
            vector: embs.get(i).and_then(floats), score: dists.get(i).and_then(|d| d.as_f64()) }).collect()
    }

    // ---- the tree ----

    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        match self.eng {
            Engine::Chroma => { let v = self.web.get(&format!("/api/v2/tenants/{}/databases", enc(&self.tenant))).await?; Ok(v.as_array().cloned().unwrap_or_default().iter().filter_map(|d| d["name"].as_str().map(str::to_string)).collect()) }
            Engine::Milvus => { let d = self.mv("/v2/vectordb/databases/list", json!({})).await?; Ok(d.as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(str::to_string)).collect()) }
            _ => Ok(vec!["default".into()]),
        }
    }
    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> {
        self.cur_db = db.to_string();
        let t = |name: String, rows: Option<u64>| TableInfo { name, kind: "collection".into(), rows, comment: String::new() };
        let mut out = vec![];
        match self.eng {
            Engine::Qdrant => {
                let v = self.web.get("/collections").await?;
                for c in v["result"]["collections"].as_array().cloned().unwrap_or_default() {
                    let n = c["name"].as_str().unwrap_or("").to_string();
                    let rows = if out.len() < 200 { self.web.get(&format!("/collections/{}", enc(&n))).await.ok().and_then(|i| i["result"]["points_count"].as_u64()) } else { None };
                    out.push(t(n, rows));
                }
            }
            Engine::Chroma => {
                let base = self.chroma(db); let dbn = self.db_name(db);
                let v = self.web.get(&format!("{base}/collections?limit=1000")).await?;
                for c in v.as_array().cloned().unwrap_or_default() {
                    let (n, id) = (c["name"].as_str().unwrap_or("").to_string(), c["id"].as_str().unwrap_or("").to_string());
                    self.chroma_ids.insert((dbn.clone(), n.clone()), id.clone());
                    let rows = if out.len() < 200 { self.web.get(&format!("{base}/collections/{id}/count")).await.ok().and_then(|x| x.as_u64()) } else { None };
                    out.push(t(n, rows));
                }
            }
            Engine::Weaviate => {
                let v = self.web.get("/v1/schema").await?;
                let names: Vec<String> = v["classes"].as_array().cloned().unwrap_or_default().iter().filter_map(|c| c["class"].as_str().map(str::to_string)).collect();
                // every count in one Aggregate
                let counts = if names.is_empty() { Value::Null } else { self.gql(&format!("{{ Aggregate {{ {} }} }}", names.iter().map(|n| format!("{n} {{ meta {{ count }} }}")).collect::<Vec<_>>().join(" "))).await.unwrap_or(Value::Null) };
                for n in names { let c = counts["Aggregate"][&n][0]["meta"]["count"].as_u64(); out.push(t(n, c)); }
            }
            Engine::Milvus => {
                let dbn = self.db_name(db);
                let d = self.mv("/v2/vectordb/collections/list", json!({ "dbName": dbn })).await?;
                for n in d.as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(str::to_string)) {
                    let s = if out.len() < 200 { self.mv("/v2/vectordb/collections/get_stats", json!({ "dbName": dbn, "collectionName": n })).await.ok() } else { None };
                    let rows = s.and_then(|s| s["rowCount"].as_u64().or_else(|| s["rowCount"].as_str().and_then(|x| x.parse().ok())));
                    out.push(t(n, rows));
                }
            }
            _ => {
                let v = self.web.get("/indexes").await?;
                for i in v["indexes"].as_array().cloned().unwrap_or_default() {
                    let n = i["name"].as_str().unwrap_or("").to_string();
                    self.pine_embed.insert(n.clone(), i["embed"].is_object());
                    if let Some(h) = i["host"].as_str().filter(|h| !h.is_empty()) {
                        let addr = https(h);
                        if let Ok((_, hh, p, _)) = super::web::parse(&addr, 0) { if let Ok(w) = Web::new(&addr, 0, (&hh, p), self.web.headers.clone(), self.web.limit.as_secs()) { self.planes.insert(n.clone(), w); } }
                    }
                    let rows = match self.planes.get(&n).cloned() { Some(w) if out.len() < 200 => w.post("/describe_index_stats", &json!({})).await.ok().and_then(|s| s["totalVectorCount"].as_u64()), _ => None };
                    out.push(t(n, rows));
                }
            }
        }
        Ok(out)
    }
    pub async fn describe(&mut self, db: &str, coll: &str) -> Result<Describe, String> {
        self.cur_db = db.to_string();
        let (settings, dims, metric, mut fields, mut indexes): (Value, u64, String, Vec<(String, String)>, Vec<Index>) = match self.eng {
            Engine::Qdrant => {
                let v = self.web.get(&format!("/collections/{}", enc(coll))).await?; let r = v["result"].clone();
                let vs = &r["config"]["params"]["vectors"];
                let one = if vs.get("size").is_some() { vs.clone() } else { vs.as_object().and_then(|o| o.values().next().cloned()).unwrap_or(Value::Null) };
                let f: Vec<(String, String)> = r["payload_schema"].as_object().cloned().unwrap_or_default().iter().map(|(k, s)| (k.clone(), s["data_type"].as_str().unwrap_or("").to_string())).collect();
                let idx = f.iter().map(|(k, _)| Index { name: k.clone(), columns: vec![k.clone()], unique: false }).collect();
                (r.clone(), one["size"].as_u64().unwrap_or(0), one["distance"].as_str().unwrap_or("").to_string(), f, idx)
            }
            Engine::Chroma => {
                let v = self.web.get(&format!("{}/collections/{}", self.chroma(db), enc(coll))).await?;
                if let Some(id) = v["id"].as_str() { self.chroma_ids.insert((self.db_name(db), coll.to_string()), id.to_string()); }
                let m = v.pointer("/configuration_json/hnsw/space").or(v.pointer("/configuration_json/spann/space")).or(v.pointer("/metadata/hnsw:space")).and_then(|x| x.as_str()).unwrap_or("l2").to_string();
                (v.clone(), v["dimension"].as_u64().unwrap_or(0), m, vec![], vec![Index { name: "hnsw".into(), columns: vec!["vector".into()], unique: false }])
            }
            Engine::Weaviate => {
                let v = self.web.get(&format!("/v1/schema/{}", enc(coll))).await?;
                let f = v["properties"].as_array().cloned().unwrap_or_default().iter().map(|p| (p["name"].as_str().unwrap_or("").to_string(), p["dataType"][0].as_str().unwrap_or("").to_string())).collect();
                let sample = self.wv_get(coll, "limit: 1", "").await.unwrap_or_default();
                let dims = sample.first().and_then(|r| r.vector.as_ref()).map(|x| x.len() as u64).unwrap_or(0);
                let it = v["vectorIndexType"].as_str().unwrap_or("hnsw").to_string();
                (v.clone(), dims, v["vectorIndexConfig"]["distance"].as_str().unwrap_or("cosine").to_string(), f, vec![Index { name: it, columns: vec!["vector".into()], unique: false }])
            }
            Engine::Milvus => {
                let dbn = self.db_name(db);
                let d = self.mv("/v2/vectordb/collections/describe", json!({ "dbName": dbn, "collectionName": coll })).await?;
                self.milvus.remove(&(dbn.clone(), coll.to_string()));
                let s = self.mv_schema(db, coll).await?;
                let mut dims = 0; let mut f = vec![];
                for x in d["fields"].as_array().cloned().unwrap_or_default() {
                    let n = x["name"].as_str().unwrap_or("").to_string(); let ty = x["type"].as_str().unwrap_or("").to_string();
                    if n == s.vec { dims = x["params"].as_array().and_then(|a| a.iter().find(|p| p["key"] == "dim")).and_then(|p| p["value"].as_str().and_then(|v| v.parse().ok()).or(p["value"].as_u64())).unwrap_or(0); continue }
                    if n == s.pk { continue }
                    f.push((n, ty));
                }
                let idx: Vec<Index> = d["indexes"].as_array().cloned().unwrap_or_default().iter().map(|i| Index { name: i["indexName"].as_str().unwrap_or("").to_string(), columns: vec![i["fieldName"].as_str().unwrap_or("").to_string()], unique: false }).collect();
                let metric = d["indexes"].as_array().and_then(|a| a.iter().find(|i| i["fieldName"] == json!(s.vec))).and_then(|i| i["metricType"].as_str()).unwrap_or("").to_string();
                (d.clone(), dims, metric, f, idx)
            }
            _ => {
                let v = self.web.get(&format!("/indexes/{}", enc(coll))).await?;
                self.pine_embed.insert(coll.to_string(), v["embed"].is_object());
                (v.clone(), v["dimension"].as_u64().unwrap_or(0), v["metric"].as_str().unwrap_or("").to_string(), vec![], vec![])
            }
        };
        // no schema: the fields seen in a sample of 50 records
        if fields.is_empty() {
            if let Ok((recs, _)) = self.fetch(db, coll, "", 0, 50).await {
                for r in &recs { for (k, v) in &r.meta { if !fields.iter().any(|(n, _)| n == k) && !v.is_null() { fields.push((k.clone(), json_type(v).to_string())) } } }
            }
        }
        let mut columns = vec![Column { name: "id".into(), ty: "id".into(), key: "PRI".into(), ..Default::default() }];
        if self.eng == Engine::Milvus { if let Some(s) = self.milvus.get(&(self.db_name(db), coll.to_string())) { if s.pk != "id" { columns[0].comment = format!("primary key field: {}", s.pk); } } }
        if self.eng == Engine::Chroma { columns.push(Column { name: "document".into(), ty: "string".into(), nullable: true, ..Default::default() }); }
        columns.extend(fields.into_iter().map(|(name, ty)| Column { name, ty, nullable: true, extra: self.meta_word().into(), ..Default::default() }));
        columns.push(Column { name: "vector".into(), ty: format!("vector({dims}) {}", metric).trim().to_string(), extra: "vector".into(), ..Default::default() });
        if indexes.is_empty() && self.eng == Engine::Pinecone { indexes.push(Index { name: "vector".into(), columns: vec!["vector".into()], unique: false }); }
        Ok(Describe { columns, indexes, fks: vec![], ddl: serde_json::to_string_pretty(&settings).unwrap_or_default() })
    }
    pub async fn routines(&mut self, _db: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![]) }

    // ---- records ----

    /// Records `offset..offset+limit` (matching `filter`, the database's own) and whether more follow.
    async fn fetch(&mut self, db: &str, coll: &str, filter: &str, offset: u64, limit: usize) -> Result<(Vec<Rec>, bool), String> {
        let want = offset + limit as u64 + 1;
        let (mut recs, cut) = match self.eng {
            Engine::Qdrant => {
                if want > MAX_SCAN { return Err(format!("Qdrant pages by scrolling: Tern shows the first {MAX_SCAN} records; narrow it with a filter")) }
                let f = json_filter(filter, "Qdrant's filter (for example {\"must\": [{\"key\": \"city\", \"match\": {\"value\": \"London\"}}]})")?;
                let path = format!("/collections/{}/points/scroll", enc(coll));
                // skip `offset` points without their payloads and vectors, following next_page_offset
                let mut next = Value::Null; let mut skipped = 0u64;
                while skipped < offset {
                    let mut b = json!({ "limit": (offset - skipped).min(1000), "with_payload": false, "with_vector": false });
                    if let Some(f) = &f { b["filter"] = f.clone(); }
                    if !next.is_null() { b["offset"] = next.clone(); }
                    let r = self.web.post(&path, &b).await?;
                    skipped += r["result"]["points"].as_array().map(|a| a.len()).unwrap_or(0) as u64;
                    next = r["result"]["next_page_offset"].clone();
                    if next.is_null() { return Ok((vec![], false)) }
                }
                let mut b = json!({ "limit": limit + 1, "with_payload": true, "with_vector": true });
                if let Some(f) = f { b["filter"] = f; }
                if !next.is_null() { b["offset"] = next; }
                let r = self.web.post(&path, &b).await?;
                (r["result"]["points"].as_array().cloned().unwrap_or_default().iter().map(Self::qdrant_rec).collect::<Vec<_>>(), false)
            }
            Engine::Chroma => {
                let mut b = json!({ "limit": limit + 1, "offset": offset, "include": ["metadatas", "documents", "embeddings"] });
                if let Some(f) = json_filter(filter, "Chroma's where (for example {\"city\": {\"$eq\": \"London\"}})")? { b["where"] = f; }
                let p = self.chroma_at(db, coll, "get").await?;
                (Self::chroma_recs(&self.web.post(&p, &b).await?, false), false)
            }
            Engine::Weaviate => {
                let mut args = format!("limit: {}, offset: {offset}", limit + 1);
                if let Some(f) = json_filter(filter, "Weaviate's where (for example {\"path\": [\"city\"], \"operator\": \"Equal\", \"valueText\": \"London\"})")? { args.push_str(&format!(", where: {}", gql_value(&f, ""))); }
                (self.wv_get(coll, &args, "").await?, false)
            }
            Engine::Milvus => {
                if want > 16_384 { return Err("Milvus reads at most 16,384 records into a page (offset + limit): narrow it with a filter".into()) }
                let s = self.mv_schema(db, coll).await?;
                let d = self.mv_loaded(db, coll, "/v2/vectordb/entities/query", json!({ "dbName": self.db_name(db), "collectionName": coll, "filter": filter.trim(), "limit": limit + 1, "offset": offset, "outputFields": ["*"] })).await?;
                (d.as_array().cloned().unwrap_or_default().iter().map(|o| Self::mv_rec(&s, o)).collect(), false)
            }
            _ => {
                let w = self.plane(coll).await?;
                if want > MAX_SCAN { return Err(format!("Pinecone lists records in pages: Tern shows the first {MAX_SCAN}; narrow it with a filter")) }
                if let Some(f) = json_filter(filter, "Pinecone's metadata filter (for example {\"genre\": {\"$eq\": \"drama\"}})")? {
                    let v = w.post("/vectors/fetch_by_metadata", &self.with_ns(json!({ "filter": f, "limit": want }))).await?;
                    (v["vectors"].as_object().cloned().unwrap_or_default().values().map(Self::pine_rec).collect::<Vec<_>>(), true)
                } else {
                    // list the ids in order, then fetch those of the page
                    let mut ids: Vec<String> = vec![]; let mut token: Option<String> = None;
                    while (ids.len() as u64) < want {
                        let v = w.get(&format!("/vectors/list?limit=100{}{}", self.ns_q(), token.as_ref().map(|t| format!("&paginationToken={}", enc(t))).unwrap_or_default())).await?;
                        ids.extend(v["vectors"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x["id"].as_str().map(str::to_string)));
                        token = v["pagination"]["next"].as_str().map(str::to_string);
                        if token.is_none() { break }
                    }
                    let more = ids.len() as u64 > offset + limit as u64;
                    let page: Vec<String> = ids.into_iter().skip(offset as usize).take(limit).collect();
                    return Ok((self.pine_fetch(&w, &page).await?, more))
                }
            }
        };
        // Pinecone's fetch_by_metadata answered from the start
        if cut { recs = recs.into_iter().skip(offset as usize).collect(); }
        let more = recs.len() > limit; recs.truncate(limit);
        Ok((recs, more))
    }
    async fn pine_fetch(&self, w: &Web, ids: &[String]) -> Result<Vec<Rec>, String> {
        if ids.is_empty() { return Ok(vec![]) }
        let q: String = ids.iter().map(|i| format!("ids={}", enc(i))).collect::<Vec<_>>().join("&");
        let v = w.get(&format!("/vectors/fetch?{q}{}", self.ns_q())).await?;
        let m = v["vectors"].as_object().cloned().unwrap_or_default();
        // in the order asked
        Ok(ids.iter().filter_map(|i| m.get(i)).map(Self::pine_rec).collect())
    }
    /// Records by id.
    async fn get_ids(&mut self, db: &str, coll: &str, ids: &[String]) -> Result<Vec<Rec>, String> {
        if ids.is_empty() { return Ok(vec![]) }
        match self.eng {
            Engine::Qdrant => { let v = self.web.post(&format!("/collections/{}/points", enc(coll)), &json!({ "ids": ids.iter().map(|i| Self::qid(i)).collect::<Vec<_>>(), "with_payload": true, "with_vector": true })).await?; Ok(v["result"].as_array().cloned().unwrap_or_default().iter().map(Self::qdrant_rec).collect()) }
            Engine::Chroma => { let p = self.chroma_at(db, coll, "get").await?; Ok(Self::chroma_recs(&self.web.post(&p, &json!({ "ids": ids, "include": ["metadatas", "documents", "embeddings"] })).await?, false)) }
            Engine::Weaviate => {
                let mut out = vec![];
                for id in ids {
                    match self.web.get(&format!("/v1/objects/{}/{}?include=vector", enc(coll), enc(id))).await {
                        Ok(o) => out.push(Rec { id: o["id"].clone(), meta: o["properties"].as_object().cloned().unwrap_or_default(), doc: None, vector: floats(&o["vector"]), score: None }),
                        Err(e) if e.starts_with("Not found") => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(out)
            }
            Engine::Milvus => {
                let s = self.mv_schema(db, coll).await?;
                let d = self.mv_loaded(db, coll, "/v2/vectordb/entities/query", json!({ "dbName": self.db_name(db), "collectionName": coll, "filter": Self::mv_ids(&s, ids), "limit": ids.len(), "outputFields": ["*"] })).await?;
                Ok(d.as_array().cloned().unwrap_or_default().iter().map(|o| Self::mv_rec(&s, o)).collect())
            }
            _ => { let w = self.plane(coll).await?; self.pine_fetch(&w, ids).await }
        }
    }
    async fn count_of(&mut self, db: &str, coll: &str, filter: &str) -> Result<u64, String> {
        match self.eng {
            Engine::Qdrant => {
                let mut b = json!({ "exact": true });
                if let Some(f) = json_filter(filter, "Qdrant's filter")? { b["filter"] = f; }
                Ok(self.web.post(&format!("/collections/{}/points/count", enc(coll)), &b).await?["result"]["count"].as_u64().unwrap_or(0))
            }
            Engine::Chroma => match json_filter(filter, "Chroma's where")? {
                None => { let p = self.chroma_at(db, coll, "count").await?; Ok(self.web.get(&p).await?.as_u64().unwrap_or(0)) }
                // count has no where: the matching ids (no metadata, no vectors)
                Some(f) => { let p = self.chroma_at(db, coll, "get").await?; Ok(self.web.post(&p, &json!({ "where": f, "include": [], "limit": 100_000 })).await?["ids"].as_array().map(|a| a.len() as u64).unwrap_or(0)) }
            },
            Engine::Weaviate => {
                let w = match json_filter(filter, "Weaviate's where")? { Some(f) => format!("(where: {})", gql_value(&f, "")), None => String::new() };
                Ok(self.gql(&format!("{{ Aggregate {{ {coll}{w} {{ meta {{ count }} }} }} }}")).await?["Aggregate"][coll][0]["meta"]["count"].as_u64().unwrap_or(0))
            }
            Engine::Milvus => {
                let d = self.mv_loaded(db, coll, "/v2/vectordb/entities/query", json!({ "dbName": self.db_name(db), "collectionName": coll, "filter": filter.trim(), "outputFields": ["count(*)"] })).await?;
                Ok(d[0]["count(*)"].as_u64().or_else(|| d[0]["count(*)"].as_str().and_then(|x| x.parse().ok())).unwrap_or(0))
            }
            _ => match json_filter(filter, "Pinecone's metadata filter")? {
                None => {
                    let w = self.plane(coll).await?;
                    let s = w.post("/describe_index_stats", &json!({})).await?;
                    let ns = self.ns();
                    Ok(if ns.is_empty() { s["totalVectorCount"].as_u64().unwrap_or(0) } else { s["namespaces"][&ns]["vectorCount"].as_u64().unwrap_or(0) })
                }
                Some(_) => { let (r, _) = self.fetch(db, coll, filter, 0, (MAX_SCAN - 1) as usize).await?; Ok(r.len() as u64) }
            },
        }
    }
    /// The records nearest to a vector (with the database's own score).
    async fn nearest(&mut self, db: &str, coll: &str, v: &[f64], filter: &str, limit: usize) -> Result<Vec<Rec>, String> {
        match self.eng {
            Engine::Qdrant => {
                let mut b = json!({ "query": v, "limit": limit, "with_payload": true, "with_vector": true });
                if let Some(n) = self.qdrant_vector_name(coll).await? { b["using"] = json!(n); }
                if let Some(f) = json_filter(filter, "Qdrant's filter")? { b["filter"] = f; }
                Ok(self.web.post(&format!("/collections/{}/points/query", enc(coll)), &b).await?["result"]["points"].as_array().cloned().unwrap_or_default().iter().map(Self::qdrant_rec).collect())
            }
            Engine::Chroma => {
                let mut b = json!({ "query_embeddings": [v], "n_results": limit, "include": ["metadatas", "documents", "embeddings", "distances"] });
                if let Some(f) = json_filter(filter, "Chroma's where")? { b["where"] = f; }
                let p = self.chroma_at(db, coll, "query").await?;
                Ok(Self::chroma_recs(&self.web.post(&p, &b).await?, true))
            }
            Engine::Weaviate => {
                let mut args = format!("nearVector: {{ vector: {} }}, limit: {limit}", json!(v));
                if let Some(f) = json_filter(filter, "Weaviate's where")? { args.push_str(&format!(", where: {}", gql_value(&f, ""))); }
                self.wv_get(coll, &args, "distance").await
            }
            Engine::Milvus => {
                let s = self.mv_schema(db, coll).await?;
                let mut b = json!({ "dbName": self.db_name(db), "collectionName": coll, "data": [v], "annsField": s.vec, "limit": limit, "outputFields": ["*"] });
                if !filter.trim().is_empty() { b["filter"] = json!(filter.trim()); }
                let d = self.mv_loaded(db, coll, "/v2/vectordb/entities/search", b).await?;
                Ok(d.as_array().cloned().unwrap_or_default().iter().map(|o| Self::mv_rec(&s, o)).collect())
            }
            _ => {
                let w = self.plane(coll).await?;
                let mut b = self.with_ns(json!({ "vector": v, "topK": limit, "includeValues": true, "includeMetadata": true }));
                if let Some(f) = json_filter(filter, "Pinecone's metadata filter")? { b["filter"] = f; }
                Ok(w.post("/query", &b).await?["matches"].as_array().cloned().unwrap_or_default().iter().map(Self::pine_rec).collect())
            }
        }
    }
    /// Text made a vector by the connection's embedding model (an OpenAI-compatible /embeddings); None when it has none.
    async fn embed(&self, text: &str) -> Result<Option<Vec<f64>>, String> {
        let Some(e) = self.cfg.embed.as_ref().filter(|e| !e.url.trim().is_empty()) else { return Ok(None) };
        let id = format!("{}#embed", self.cfg.id);
        let key = tokio::task::spawn_blocking(move || super::keychain::get(&id)).await.ok().flatten().unwrap_or_default();
        let url = e.url.trim().trim_end_matches('/').to_string();
        let (_, h, p, _) = super::web::parse(&url, 0)?;
        let headers = if key.is_empty() { vec![] } else { vec![("Authorization".to_string(), format!("Bearer {key}"))] };
        let w = Web::new(&url, 0, (&h, p), headers, 60)?;
        let v = w.post("/embeddings", &json!({ "model": e.model, "input": [text] })).await.map_err(|x| format!("The embedding model's server: {x}"))?;
        floats(&v["data"][0]["embedding"]).filter(|x| !x.is_empty()).map(Some).ok_or_else(|| "The embedding model's server answered without an embedding".into())
    }

    // ---- writes ----

    async fn upsert(&mut self, db: &str, coll: &str, recs: Vec<Rec>) -> Result<u64, String> {
        let n = recs.len() as u64;
        if n == 0 { return Ok(0) }
        match self.eng {
            Engine::Qdrant => {
                let name = self.qdrant_vector_name(coll).await?;
                let pts: Vec<Value> = recs.iter().map(|r| { let v = json!(r.vector.clone().unwrap_or_default()); json!({ "id": r.id, "vector": match &name { Some(n) => json!({ n: v }), None => v }, "payload": r.meta }) }).collect();
                self.web.call("PUT", &format!("/collections/{}/points?wait=true", enc(coll)), Some(&json!({ "points": pts }))).await?;
            }
            Engine::Chroma => {
                let mut b = json!({ "ids": recs.iter().map(|r| id_text(&r.id)).collect::<Vec<_>>(), "embeddings": recs.iter().map(|r| r.vector.clone().unwrap_or_default()).collect::<Vec<_>>(),
                    "metadatas": recs.iter().map(|r| if r.meta.is_empty() { Value::Null } else { Value::Object(r.meta.clone()) }).collect::<Vec<_>>() });
                if recs.iter().any(|r| r.doc.is_some()) { b["documents"] = json!(recs.iter().map(|r| r.doc.clone()).collect::<Vec<_>>()); }
                let p = self.chroma_at(db, coll, "upsert").await?;
                self.web.post(&p, &b).await?;
            }
            Engine::Weaviate => {
                let objs: Vec<Value> = recs.iter().map(|r| { let mut o = json!({ "class": coll, "id": r.id, "properties": r.meta }); if let Some(v) = &r.vector { o["vector"] = json!(v); } o }).collect();
                let v = self.web.post("/v1/batch/objects", &json!({ "objects": objs })).await?;
                if let Some(e) = v.as_array().and_then(|a| a.iter().find_map(|o| o.pointer("/result/errors/error/0/message").and_then(|m| m.as_str()))) { return Err(format!("Weaviate said: {e}")) }
            }
            Engine::Milvus => {
                let s = self.mv_schema(db, coll).await?;
                let data: Vec<Value> = recs.iter().map(|r| { let mut o = r.meta.clone(); o.insert(s.pk.clone(), if s.pk_int { id_text(&r.id).parse::<i64>().map(|x| json!(x)).unwrap_or(r.id.clone()) } else { json!(id_text(&r.id)) }); if let Some(v) = &r.vector { o.insert(s.vec.clone(), json!(v)); } Value::Object(o) }).collect();
                let d = self.mv("/v2/vectordb/entities/upsert", json!({ "dbName": self.db_name(db), "collectionName": coll, "data": data })).await?;
                return Ok(d["upsertCount"].as_u64().unwrap_or(n))
            }
            _ => {
                let w = self.plane(coll).await?;
                let vs: Vec<Value> = recs.iter().map(|r| { let mut o = json!({ "id": id_text(&r.id), "values": r.vector.clone().unwrap_or_default() }); if !r.meta.is_empty() { o["metadata"] = Value::Object(r.meta.clone()); } o }).collect();
                let v = w.post("/vectors/upsert", &self.with_ns(json!({ "vectors": vs }))).await?;
                return Ok(v["upsertedCount"].as_u64().unwrap_or(n))
            }
        }
        Ok(n)
    }
    /// Delete by ids, or by the database's own filter; how many went.
    async fn delete(&mut self, db: &str, coll: &str, ids: Option<Vec<String>>, filter: Option<String>) -> Result<u64, String> {
        let before = match (&ids, &filter) { (None, Some(f)) => self.count_of(db, coll, f).await.unwrap_or(0), (Some(i), _) => i.len() as u64, _ => return Err("Say which records: {\"ids\": [...]} or {\"filter\": ...}".into()) };
        match self.eng {
            Engine::Qdrant => {
                let b = match (&ids, &filter) { (Some(i), _) => json!({ "points": i.iter().map(|x| Self::qid(x)).collect::<Vec<_>>() }), (_, Some(f)) => json!({ "filter": json_filter(f, "Qdrant's filter")?.unwrap_or(json!({})) }), _ => unreachable!() };
                self.web.post(&format!("/collections/{}/points/delete?wait=true", enc(coll)), &b).await?;
            }
            Engine::Chroma => {
                let b = match (&ids, &filter) { (Some(i), _) => json!({ "ids": i }), (_, Some(f)) => json!({ "where": json_filter(f, "Chroma's where")?.unwrap_or(json!({})) }), _ => unreachable!() };
                let p = self.chroma_at(db, coll, "delete").await?;
                self.web.post(&p, &b).await?;
            }
            Engine::Weaviate => match (&ids, &filter) {
                (Some(i), _) => { for id in i { self.web.call("DELETE", &format!("/v1/objects/{}/{}", enc(coll), enc(id)), None).await?; } }
                (_, Some(f)) => {
                    let v = self.web.call("DELETE", "/v1/batch/objects", Some(&json!({ "match": { "class": coll, "where": json_filter(f, "Weaviate's where")?.ok_or("Weaviate deletes by a where filter")? }, "output": "minimal" }))).await?;
                    return Ok(v["results"]["successful"].as_u64().unwrap_or(before))
                }
                _ => unreachable!(),
            },
            Engine::Milvus => {
                let s = self.mv_schema(db, coll).await?;
                let f = match (&ids, &filter) { (Some(i), _) => Self::mv_ids(&s, i), (_, Some(f)) => f.trim().to_string(), _ => unreachable!() };
                let d = self.mv("/v2/vectordb/entities/delete", json!({ "dbName": self.db_name(db), "collectionName": coll, "filter": f })).await?;
                return Ok(d["deleteCount"].as_u64().unwrap_or(before))
            }
            _ => {
                let w = self.plane(coll).await?;
                let b = match (&ids, &filter) { (Some(i), _) => json!({ "ids": i }), (_, Some(f)) => json!({ "filter": json_filter(f, "Pinecone's metadata filter")?.unwrap_or(json!({})) }), _ => unreachable!() };
                w.post("/vectors/delete", &self.with_ns(b)).await?;
            }
        }
        Ok(before)
    }
    /// A record's metadata changed: each field set, a null removes it.
    async fn set_meta(&mut self, db: &str, coll: &str, id: &str, changes: &Map<String, Value>, doc: Option<String>) -> Result<u64, String> {
        let sets: Map<String, Value> = changes.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect();
        let gone: Vec<String> = changes.iter().filter(|(_, v)| v.is_null()).map(|(k, _)| k.clone()).collect();
        match self.eng {
            Engine::Qdrant => {
                if !sets.is_empty() { self.web.post(&format!("/collections/{}/points/payload?wait=true", enc(coll)), &json!({ "payload": sets, "points": [Self::qid(id)] })).await?; }
                if !gone.is_empty() { self.web.post(&format!("/collections/{}/points/payload/delete?wait=true", enc(coll)), &json!({ "keys": gone, "points": [Self::qid(id)] })).await?; }
            }
            Engine::Chroma => {
                let mut b = json!({ "ids": [id] });
                if !changes.is_empty() { b["metadatas"] = json!([changes]); }
                if let Some(d) = doc { b["documents"] = json!([d]); }
                let p = self.chroma_at(db, coll, "update").await?;
                self.web.post(&p, &b).await?;
            }
            Engine::Weaviate if gone.is_empty() => { self.web.call("PATCH", &format!("/v1/objects/{}/{}", enc(coll), enc(id)), Some(&json!({ "class": coll, "properties": sets }))).await?; }
            // a property removed: the whole object written again without it
            Engine::Weaviate => {
                let o = self.web.get(&format!("/v1/objects/{}/{}?include=vector", enc(coll), enc(id))).await?;
                let mut props = o["properties"].as_object().cloned().unwrap_or_default();
                for k in &gone { props.remove(k); } props.extend(sets);
                let mut b = json!({ "class": coll, "id": id, "properties": props });
                if o["vector"].is_array() { b["vector"] = o["vector"].clone(); }
                self.web.call("PUT", &format!("/v1/objects/{}/{}", enc(coll), enc(id)), Some(&b)).await?;
            }
            Engine::Pinecone if gone.is_empty() => { let w = self.plane(coll).await?; w.post("/vectors/update", &self.with_ns(json!({ "id": id, "setMetadata": sets }))).await?; }
            // Milvus (upsert is the way to change), Pinecone with a field removed: the record read, changed, written again
            _ => {
                let mut r = self.get_ids(db, coll, &[id.to_string()]).await?.into_iter().next().ok_or("No record with that id")?;
                for k in &gone { r.meta.remove(k); } r.meta.extend(sets);
                self.upsert(db, coll, vec![r]).await?;
            }
        }
        Ok(1)
    }
    /// A record from JSON: {"id", "vector" (or "values" / "embedding"), "metadata" (or "payload" / "properties"),
    /// "document"}; no id: a new one.
    fn rec_of(&self, o: &Value) -> Result<Rec, String> {
        let o = o.as_object().ok_or("A record is a JSON object: {\"id\": …, \"vector\": […], \"metadata\": {…}}")?;
        let id = match o.get("id") { Some(Value::Null) | None => match self.eng { Engine::Milvus => Value::Null, _ => json!(uuid()) }, Some(v) => v.clone() };
        let vector = ["vector", "values", "embedding"].iter().find_map(|k| o.get(*k)).and_then(floats);
        let meta = ["metadata", "payload", "properties"].iter().find_map(|k| o.get(*k)).and_then(|m| m.as_object()).cloned().unwrap_or_default();
        let id = if self.eng == Engine::Qdrant { if let Value::String(s) = &id { Self::qid(s) } else { id } } else { id };
        Ok(Rec { id, meta, doc: o.get("document").and_then(|d| d.as_str()).map(str::to_string), vector, score: None })
    }
    async fn create(&mut self, db: &str, coll: &str, spec: &Value) -> Result<(), String> {
        let dims = spec["dims"].as_u64().or(spec["dimension"].as_u64()).unwrap_or(0);
        let metric = spec["metric"].as_str().unwrap_or("cosine").to_lowercase();
        let m = |q: [&str; 3]| -> String { match metric.as_str() { "dot" | "ip" | "dotproduct" => q[1], "euclid" | "l2" | "euclidean" => q[2], _ => q[0] }.to_string() };
        let mut extra = spec.as_object().cloned().unwrap_or_default(); extra.remove("dims"); extra.remove("dimension"); extra.remove("metric");
        let merge = |mut b: Value| { if let Some(o) = b.as_object_mut() { for (k, v) in &extra { o.insert(k.clone(), v.clone()); } } b };
        let need_dims = || if dims == 0 { Err("Say the vectors' size: {\"dims\": 384, \"metric\": \"cosine\"}".to_string()) } else { Ok(()) };
        match self.eng {
            Engine::Qdrant => { need_dims()?; self.web.call("PUT", &format!("/collections/{}", enc(coll)), Some(&merge(json!({ "vectors": { "size": dims, "distance": m(["Cosine", "Dot", "Euclid"]) } })))).await?; }
            Engine::Chroma => { let b = merge(json!({ "name": coll, "configuration": { "hnsw": { "space": m(["cosine", "ip", "l2"]) } } })); self.web.post(&format!("{}/collections", self.chroma(db)), &b).await?; }
            Engine::Weaviate => { self.web.post("/v1/schema", &merge(json!({ "class": coll, "vectorizer": "none", "vectorIndexConfig": { "distance": m(["cosine", "dot", "l2-squared"]) } }))).await?; self.weaviate.remove(coll); }
            Engine::Milvus => { need_dims()?; self.mv("/v2/vectordb/collections/create", merge(json!({ "dbName": self.db_name(db), "collectionName": coll, "dimension": dims, "metricType": m(["COSINE", "IP", "L2"]) }))).await?; }
            _ => { need_dims()?; self.web.post("/indexes", &merge(json!({ "name": coll, "dimension": dims, "metric": m(["cosine", "dotproduct", "euclidean"]), "spec": { "serverless": { "cloud": "aws", "region": "us-east-1" } } }))).await?; }
        }
        Ok(())
    }
    async fn drop_coll(&mut self, db: &str, coll: &str) -> Result<(), String> {
        match self.eng {
            Engine::Qdrant => { self.web.call("DELETE", &format!("/collections/{}", enc(coll)), None).await?; self.qdrant_named.remove(coll); }
            Engine::Chroma => { self.web.call("DELETE", &format!("{}/collections/{}", self.chroma(db), enc(coll)), None).await?; self.chroma_ids.remove(&(self.db_name(db), coll.to_string())); }
            Engine::Weaviate => { self.web.call("DELETE", &format!("/v1/schema/{}", enc(coll)), None).await?; self.weaviate.remove(coll); }
            Engine::Milvus => { self.mv("/v2/vectordb/collections/drop", json!({ "dbName": self.db_name(db), "collectionName": coll })).await?; self.milvus.remove(&(self.db_name(db), coll.to_string())); }
            _ => { self.web.call("DELETE", &format!("/indexes/{}", enc(coll)), None).await?; self.planes.remove(coll); }
        }
        Ok(())
    }

    /// Records as rows: [score], id, the metadata fields (first-seen order), [document], vector; each also as JSON.
    fn rows_of(&self, recs: &[Rec], scored: bool) -> Rows {
        let mut names: Vec<String> = vec![]; let mut tys: Vec<&'static str> = vec![];
        for r in recs { for (k, v) in &r.meta { match names.iter().position(|n| n == k) { None => { names.push(k.clone()); tys.push(json_type(v)) } Some(i) if tys[i] == "null" => tys[i] = json_type(v), _ => {} } } }
        let dims = recs.iter().find_map(|r| r.vector.as_ref().map(|v| v.len())).unwrap_or(0);
        let mut cols = vec![];
        if scored { cols.push(Col { name: "score".into(), ty: "float".into() }); }
        let id_ty = if recs.iter().all(|r| r.id.is_number()) && !recs.is_empty() { "int" } else { "string" };
        cols.push(Col { name: "id".into(), ty: id_ty.into() });
        cols.extend(names.iter().zip(&tys).map(|(n, t)| Col { name: n.clone(), ty: if *t == "null" { "string".into() } else { (*t).into() } }));
        let chroma = self.eng == Engine::Chroma;
        if chroma { cols.push(Col { name: "document".into(), ty: "string".into() }); }
        cols.push(Col { name: "vector".into(), ty: format!("vector({dims})") });
        let mut rows = vec![]; let mut docs = vec![];
        for r in recs {
            let mut row = vec![];
            if scored { row.push(r.score.map(|s| s.to_string())); }
            row.push(Some(id_text(&r.id)));
            for n in &names { row.push(r.meta.get(n).and_then(cell)); }
            if chroma { row.push(r.doc.clone()); }
            row.push(r.vector.as_ref().map(|v| preview(v)));
            rows.push(row);
            let mut d = Map::new();
            d.insert("id".into(), r.id.clone());
            if scored { d.insert("score".into(), json!(r.score)); }
            d.insert(self.meta_word().into(), Value::Object(r.meta.clone()));
            if chroma { d.insert("document".into(), json!(r.doc)); }
            if let Some(v) = &r.vector { d.insert("vector".into(), json!(v.iter().take(8).collect::<Vec<_>>())); d.insert("dims".into(), json!(v.len())); }
            docs.push(serde_json::to_string_pretty(&Value::Object(d)).unwrap_or_default());
        }
        Rows { cols, rows, key_col: Some(if scored { 1 } else { 0 }), docs, ..Default::default() }
    }

    pub async fn page(&mut self, db: &str, coll: &str, filter: &str, _order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        self.cur_db = db.to_string();
        let t0 = Instant::now();
        let (recs, more) = self.fetch(db, coll, filter, offset, limit).await?;
        let mut r = self.rows_of(&recs, false);
        r.more = more; r.ms = t0.elapsed().as_millis() as u64;
        Ok(r)
    }
    pub async fn count(&mut self, db: &str, coll: &str, filter: &str) -> Result<u64, String> { self.count_of(db, coll, filter).await }
    /// A similarity search: by a vector, a record's id (its vector), or text (the connection's embedding model, else
    /// the database's own: Weaviate's vectorizer, Pinecone's integrated model).
    pub async fn search(&mut self, db: &str, coll: &str, q: &Search) -> Result<Rows, String> {
        let t0 = Instant::now();
        let limit = if q.limit == 0 { 10 } else { q.limit };
        let recs = if let Some(v) = q.vector.as_ref().filter(|v| !v.is_empty()) {
            // f32 → f64 by its shortest decimal (0.1, not 0.10000000149011612)
            self.nearest(db, coll, &v.iter().map(|x| x.to_string().parse::<f64>().unwrap_or(*x as f64)).collect::<Vec<_>>(), &q.filter, limit).await?
        } else if let Some(id) = q.id.as_ref().filter(|i| !i.trim().is_empty()) {
            let r = self.get_ids(db, coll, &[id.trim().to_string()]).await?;
            let v = r.first().ok_or_else(|| format!("No record with the id {id}"))?.vector.clone().filter(|v| !v.is_empty()).ok_or("That record has no vector to search with")?;
            self.nearest(db, coll, &v, &q.filter, limit).await?
        } else if !q.text.trim().is_empty() {
            if let Some(v) = self.embed(q.text.trim()).await? { self.nearest(db, coll, &v, &q.filter, limit).await? }
            else { self.own_text_search(db, coll, q.text.trim(), &q.filter, limit).await? }
        } else { return Err("Search by text, a vector or a record's id".into()) };
        let mut r = self.rows_of(&recs, true);
        r.ms = t0.elapsed().as_millis() as u64;
        r.note = match self.eng {
            Engine::Chroma | Engine::Weaviate => "score: distance (lower is closer)",
            Engine::Milvus => "score: Milvus' distance (COSINE and IP: higher is closer; L2: lower)",
            Engine::Qdrant => "score: Qdrant's score (Cosine and Dot: higher is closer; Euclid: lower)",
            _ => "score: similarity (higher is closer)",
        }.into();
        Ok(r)
    }
    /// Text search with the database's own model, where it has one.
    async fn own_text_search(&mut self, db: &str, coll: &str, text: &str, filter: &str, limit: usize) -> Result<Vec<Rec>, String> {
        let _ = db;
        let vectorizer = if self.eng == Engine::Weaviate { self.wv_class(coll).await?.vectorizer } else { String::new() };
        match self.eng {
            Engine::Weaviate if vectorizer != "none" => {
                let mut args = format!("nearText: {{ concepts: [{}] }}, limit: {limit}", json!(text));
                if let Some(f) = json_filter(filter, "Weaviate's where")? { args.push_str(&format!(", where: {}", gql_value(&f, ""))); }
                self.wv_get(coll, &args, "distance").await
            }
            Engine::Pinecone => {
                let w = self.plane(coll).await?;
                if !self.pine_embed.get(coll).copied().unwrap_or(false) { return Err(TEXT_NEEDS.into()) }
                let ns = { let n = self.ns(); if n.is_empty() { "__default__".to_string() } else { n } };
                let mut qy = json!({ "inputs": { "text": text }, "top_k": limit });
                if let Some(f) = json_filter(filter, "Pinecone's metadata filter")? { qy["filter"] = f; }
                let v = w.post(&format!("/records/namespaces/{}/search", enc(&ns)), &json!({ "query": qy })).await?;
                Ok(v["result"]["hits"].as_array().cloned().unwrap_or_default().iter().map(|h| Rec { id: h["_id"].clone(), meta: h["fields"].as_object().cloned().unwrap_or_default(), doc: None, vector: None, score: h["_score"].as_f64() }).collect())
            }
            _ => Err(TEXT_NEEDS.into()),
        }
    }

    // ---- the console ----

    /// Tern's vector commands, one per line (the same for all five), or the database's own HTTP API (`GET /path`,
    /// `POST /path {json}`…). The result of the last line; `affected` added up.
    pub async fn run(&mut self, text: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let t0 = Instant::now();
        let fut = async {
            let mut last = Rows::default(); let mut affected = 0;
            for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//")) {
                last = self.command(l, limit).await?;
                affected += last.affected;
            }
            last.affected = affected;
            Ok::<Rows, String>(last)
        };
        let mut r = if timeout_s > 0 { tokio::time::timeout(Duration::from_secs(timeout_s as u64), fut).await.map_err(|_| "Stopped: it ran longer than the time limit.".to_string())?? } else { fut.await? };
        r.ms = t0.elapsed().as_millis() as u64;
        Ok(r)
    }
    async fn command(&mut self, line: &str, limit: usize) -> Result<Rows, String> {
        let (word, rest) = line.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((line, ""));
        // the database's own API
        if rest.starts_with('/') && matches!(word.to_uppercase().as_str(), "GET" | "POST" | "PUT" | "PATCH" | "DELETE") {
            let (path, body) = rest.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((rest, ""));
            let body: Option<Value> = if body.is_empty() { None } else { Some(serde_json::from_str(body).map_err(|e| format!("The body is not JSON ({e})"))?) };
            let v = self.web.call(&word.to_uppercase(), path, body.as_ref()).await?;
            let mut r = json_rows(&v, limit);
            if word.to_uppercase() != "GET" { r.affected = 0; }
            return Ok(r)
        }
        let db = self.db_name("");
        let cmd = word.to_lowercase();
        if cmd == "collections" {
            let t = self.tables(&db).await?;
            return Ok(Rows { cols: vec![Col { name: "collection".into(), ty: "string".into() }, Col { name: "records".into(), ty: "int".into() }], rows: t.into_iter().map(|t| vec![Some(t.name), t.rows.map(|n| n.to_string())]).collect(), ..Default::default() })
        }
        let (coll, arg) = rest.split_once(char::is_whitespace).map(|(a, b)| (a.trim_matches('"').to_string(), b.trim())).unwrap_or((rest.trim_matches('"').to_string(), ""));
        if coll.is_empty() { return Err(format!("Which collection? ({cmd} <collection> …)")) }
        let j: Value = if arg.is_empty() { Value::Null } else { serde_json::from_str(arg).map_err(|e| format!("After the collection's name comes JSON ({e})"))? };
        let filter_text = |v: &Value| -> String { match v { Value::Null => String::new(), Value::String(s) => s.clone(), x => x.to_string() } };
        match cmd.as_str() {
            "info" => {
                let d = self.describe(&db, &coll).await?;
                Ok(Rows { cols: vec![Col { name: "field".into(), ty: "string".into() }, Col { name: "type".into(), ty: "string".into() }, Col { name: "key".into(), ty: "string".into() }],
                    rows: d.columns.iter().map(|c| vec![Some(c.name.clone()), Some(c.ty.clone()), Some(c.key.clone()).filter(|k| !k.is_empty())]).collect(), note: d.ddl, ..Default::default() })
            }
            "count" => { let n = self.count_of(&db, &coll, &filter_text(if j.get("filter").is_some() { &j["filter"] } else { &j })).await?; Ok(Rows { cols: vec![Col { name: "count".into(), ty: "int".into() }], rows: vec![vec![Some(n.to_string())]], ..Default::default() }) }
            "get" => {
                if let Some(ids) = j["ids"].as_array() { let ids: Vec<String> = ids.iter().map(id_text).collect(); let r = self.get_ids(&db, &coll, &ids).await?; return Ok(self.rows_of(&r, false)) }
                let n = j["limit"].as_u64().map(|n| n as usize).unwrap_or(limit).min(limit.max(1));
                let (r, more) = self.fetch(&db, &coll, &filter_text(&j["filter"]), j["offset"].as_u64().unwrap_or(0), n).await?;
                let mut rows = self.rows_of(&r, false); rows.more = more; Ok(rows)
            }
            "search" => {
                let q = Search { text: j["text"].as_str().unwrap_or("").to_string(), vector: j["vector"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64().map(|f| f as f32)).collect()), id: j.get("id").filter(|x| !x.is_null()).map(id_text),
                    filter: filter_text(&j["filter"]), limit: j["limit"].as_u64().map(|n| n as usize).unwrap_or(10).min(limit.max(1)) };
                self.search(&db, &coll, &q).await
            }
            "upsert" => {
                let recs = match &j { Value::Array(a) => a.iter().map(|o| self.rec_of(o)).collect::<Result<Vec<_>, _>>()?, o => vec![self.rec_of(o)?] };
                let n = self.upsert(&db, &coll, recs).await?;
                Ok(Rows { affected: n, note: format!("{n} record{} written", if n == 1 { "" } else { "s" }), ..Default::default() })
            }
            "delete" => {
                let ids = j["ids"].as_array().map(|a| a.iter().map(id_text).collect::<Vec<_>>());
                let f = j.get("filter").map(&filter_text).filter(|f| !f.trim().is_empty() && f.trim() != "{}");
                if ids.is_none() && f.is_none() { return Err("Say which records: delete <collection> {\"ids\": [...]} or {\"filter\": ...} (an empty filter would delete everything: drop the collection instead)".into()) }
                let n = self.delete(&db, &coll, ids, f).await?;
                Ok(Rows { affected: n, note: format!("{n} record{} deleted", if n == 1 { "" } else { "s" }), ..Default::default() })
            }
            "create" => { self.create(&db, &coll, &j).await?; Ok(Rows { note: format!("{coll} created"), ..Default::default() }) }
            "drop" => { self.drop_coll(&db, &coll).await?; Ok(Rows { note: format!("{coll} dropped"), ..Default::default() }) }
            _ => Err(format!("Unknown command {word}: collections, info, count, get, search, upsert, delete, create, drop, or the API itself (GET /path)")),
        }
    }
    /// Claude's reads: only a read command (collections, info, count, get, search, GET), one at a time, capped.
    pub async fn read(&mut self, text: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//")).collect();
        if lines.len() > 1 { return Err("One statement at a time".into()) }
        let st = classify(text);
        if st.kind != Kind::Read { return Err(format!("Not a read ({}): it needs permission to change data", st.verb)) }
        self.run(text, limit, if timeout_s == 0 { 30 } else { timeout_s }).await
    }
    pub async fn rows_touched(&mut self, _text: &str) -> Option<u64> { None }
    pub async fn exec(&mut self, text: &str) -> Result<(), String> {
        if matches!(super::safety::classify(text).kind, Kind::Tx) { return Ok(()) }
        self.run(text, 1, 0).await.map(|_| ())
    }
    pub async fn explain(&mut self, _text: &str) -> Result<String, String> { Err("Vector databases have no query plan".into()) }
    /// The grid's and Claude's changes: "save" with a key changes the metadata (null removes a field); without a key
    /// adds a record {"id", "vector", "metadata"}; "delete" deletes it.
    pub async fn change(&mut self, db: &str, coll: &str, c: &Change) -> Result<u64, String> {
        match (c.op.as_str(), &c.key) {
            ("delete", Some(k)) => self.delete(db, coll, Some(vec![k.clone()]), None).await,
            ("save", Some(k)) => {
                // the JSON editor: the whole record under ""; its metadata replaces the old (a field left out is removed)
                if let Some(whole) = c.values.get("").and_then(|v| v.as_object()) {
                    let new = ["metadata", "payload", "properties"].iter().find_map(|w| whole.get(*w)).and_then(|m| m.as_object()).cloned().unwrap_or_default();
                    let old = self.get_ids(db, coll, &[k.clone()]).await?.into_iter().next().ok_or("No record with that id")?;
                    let mut ch = new.clone();
                    for key in old.meta.keys() { if !new.contains_key(key) { ch.insert(key.clone(), Value::Null); } }
                    let doc = whole.get("document").and_then(|d| d.as_str()).map(str::to_string).filter(|d| Some(d) != old.doc.as_ref());
                    return self.set_meta(db, coll, k, &ch, doc).await
                }
                let mut ch = c.values.clone();
                let doc = if self.eng == Engine::Chroma { ch.remove("document").and_then(|d| d.as_str().map(str::to_string)) } else { None };
                ch.remove("id"); ch.remove("vector"); ch.remove("score");
                self.set_meta(db, coll, k, &ch, doc).await
            }
            ("save", None) => { let r = self.rec_of(&Value::Object(c.values.clone()))?; self.upsert(db, coll, vec![r]).await }
            (op, _) => Err(format!("Not a change Tern knows for a vector database: {op}")),
        }
    }
}

/// A JSON filter written as a GraphQL input value (Weaviate's where): keys bare, the operator an enum.
fn gql_value(v: &Value, key: &str) -> String {
    match v {
        Value::Object(o) => format!("{{ {} }}", o.iter().map(|(k, x)| format!("{k}: {}", gql_value(x, k))).collect::<Vec<_>>().join(", ")),
        Value::Array(a) => format!("[{}]", a.iter().map(|x| gql_value(x, key)).collect::<Vec<_>>().join(", ")),
        Value::String(s) if key == "operator" => s.clone(),
        x => x.to_string(),
    }
}
/// An API's answer as rows: an array of objects → a column per key; a single value or object → one row. The usual
/// envelopes are opened (Qdrant's "result", Milvus' "data", an object holding one list).
fn json_rows(v: &Value, limit: usize) -> Rows {
    let mut v = v.clone();
    if v.get("result").is_some() && (v.get("status").is_some() || v.get("time").is_some()) { v = v["result"].clone(); }
    if v.get("data").is_some() && v.get("code").is_some() { v = v["data"].clone(); }
    if let Some(o) = v.as_object() { let lists: Vec<&Value> = o.values().filter(|x| x.as_array().is_some_and(|a| a.first().is_some_and(|f| f.is_object()))).collect(); if lists.len() == 1 && o.len() <= 3 { v = lists[0].clone(); } }
    let mut r = Rows::default();
    match &v {
        Value::Array(a) if a.iter().all(|x| x.is_object()) && !a.is_empty() => {
            for o in a { for k in o.as_object().unwrap().keys() { if !r.cols.iter().any(|c| &c.name == k) { r.cols.push(Col { name: k.clone(), ty: json_type(&o[k]).into() }) } } }
            for o in a { if r.rows.len() >= limit { r.more = true; break } r.rows.push(r.cols.iter().map(|c| cell(&o[&c.name])).collect()); }
            r.docs = a.iter().take(r.rows.len()).map(|o| serde_json::to_string_pretty(o).unwrap_or_default()).collect();
        }
        Value::Array(a) => { r.cols = vec![Col { name: "value".into(), ty: "json".into() }]; for x in a { if r.rows.len() >= limit { r.more = true; break } r.rows.push(vec![cell(x)]); } }
        Value::Object(o) => { r.cols = o.iter().map(|(k, x)| Col { name: k.clone(), ty: json_type(x).into() }).collect(); r.rows = vec![o.values().map(cell).collect()]; r.docs = vec![serde_json::to_string_pretty(&v).unwrap_or_default()]; }
        Value::Null => {}
        x => { r.cols = vec![Col { name: "result".into(), ty: json_type(x).into() }]; r.rows = vec![vec![cell(x)]]; }
    }
    r
}

/// What a console line does: Read (collections, info, count, get, search, GET), Write (upsert, delete, POST / PUT /
/// PATCH: the API's own, not known, so a change), Schema (create, drop, DELETE /path). `verb`: the command in capitals;
/// `no_where`: a delete with only an empty filter. Several lines: the strongest.
pub fn classify(text: &str) -> Statement {
    let mut best: Option<Statement> = None;
    for l in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//")) {
        let (word, rest) = l.split_once(char::is_whitespace).map(|(a, b)| (a, b.trim())).unwrap_or((l, ""));
        let raw = rest.starts_with('/');
        let verb = word.to_uppercase();
        let kind = match (verb.as_str(), raw) {
            ("GET", true) => Kind::Read,
            ("POST" | "PUT" | "PATCH", true) => Kind::Write,
            ("DELETE", true) => Kind::Schema,
            ("COLLECTIONS" | "INFO" | "COUNT" | "GET" | "SEARCH", _) => Kind::Read,
            ("UPSERT" | "DELETE", _) => Kind::Write,
            ("CREATE" | "DROP", _) => Kind::Schema,
            _ => Kind::Other,
        };
        let no_where = verb == "DELETE" && !raw && {
            let arg = rest.split_once(char::is_whitespace).map(|x| x.1.trim()).unwrap_or("");
            let j: Value = serde_json::from_str(arg).unwrap_or(Value::Null);
            j.get("ids").is_none() && match j.get("filter") { None => true, Some(f) => f.is_null() || f.as_object().is_some_and(|o| o.is_empty()) || f.as_str().is_some_and(|s| s.trim().is_empty()) }
        };
        let st = Statement { text: l.to_string(), kind, verb, no_where };
        let rank = |k: Kind| match k { Kind::Schema => 3, Kind::Write => 2, Kind::Read => 1, _ => 0 };
        if best.as_ref().is_none_or(|b| rank(st.kind) > rank(b.kind) || (st.no_where && !b.no_where)) { best = Some(st); }
    }
    let mut s = best.unwrap_or(Statement { text: String::new(), kind: Kind::Other, verb: String::new(), no_where: false });
    if text.lines().filter(|l| !l.trim().is_empty()).count() > 1 { s.text = text.to_string(); }
    s
}

#[cfg(test)]
mod tests {
    use super::super::web::fake::Fake;
    use super::*;

    fn cfg(engine: &str, addr: &str, user: &str, id: &str) -> DbConn {
        serde_json::from_value(json!({ "id": id, "name": engine, "engine": engine, "host": addr, "user": user })).unwrap()
    }
    fn names(r: &Rows) -> Vec<&str> { r.cols.iter().map(|c| c.name.as_str()).collect() }
    /// A fake OpenAI-compatible embeddings server and a connection set to use it (its key in the test Keychain).
    async fn embedder(c: &mut DbConn) -> Fake {
        let e = Fake::start().await;
        e.on_if("POST", "/v1/embeddings", |r| r.json()["model"] == "mini" && r.json()["input"][0] == "red shoes", 200, r#"{"object":"list","data":[{"object":"embedding","index":0,"embedding":[0.5,0.25,0.125,1.0]}],"model":"mini"}"#);
        c.embed = Some(super::super::config::Embed { url: format!("{}/v1", e.addr), model: "mini".into() });
        super::super::keychain::set(&format!("{}#embed", c.id), "ekey").unwrap();
        e
    }
    fn q(text: &str, vector: Option<Vec<f32>>, id: Option<&str>, filter: &str) -> Search { Search { text: text.into(), vector, id: id.map(str::to_string), filter: filter.into(), limit: 0 } }

    #[tokio::test]
    async fn qdrant() {
        let f = Fake::start().await;
        f.on("GET", "/collections", 200, r#"{"result":{"collections":[{"name":"docs"}]},"status":"ok","time":0.001}"#);
        f.on("GET", "/collections/docs", 200, r#"{"result":{"status":"green","points_count":3,"config":{"params":{"vectors":{"size":4,"distance":"Cosine"}}},"payload_schema":{"city":{"data_type":"keyword","points":3}}},"status":"ok"}"#);
        let pts = r#"{"result":{"points":[{"id":1,"payload":{"city":"London","n":2},"vector":[0.1,0.2,0.3,0.4]},{"id":"5c56c793-69f3-4fbf-87e6-c4bf54c28c26","payload":{"city":"Paris"},"vector":[0.5,0.6,0.7,0.8]}],"next_page_offset":null},"status":"ok"}"#;
        f.on("POST", "/collections/docs/points/scroll", 200, pts);
        f.on_if("POST", "/collections/docs/points/scroll", |r| r.json()["with_payload"] == false, 200, r#"{"result":{"points":[{"id":1},{"id":2}],"next_page_offset":3},"status":"ok"}"#);
        f.on("POST", "/collections/docs/points/count", 200, r#"{"result":{"count":7},"status":"ok"}"#);
        f.on("POST", "/collections/docs/points/query", 200, r#"{"result":{"points":[{"id":1,"score":0.93,"payload":{"city":"London"},"vector":[0.1,0.2,0.3,0.4]}]},"status":"ok"}"#);
        f.on("POST", "/collections/docs/points", 200, r#"{"result":[{"id":1,"payload":{"city":"London"},"vector":[1.0,0.0,0.0,0.0]}],"status":"ok"}"#);
        for p in ["/collections/docs/points/delete", "/collections/docs/points/payload", "/collections/docs/points/payload/delete"] { f.on("POST", p, 200, r#"{"result":{"operation_id":1,"status":"completed"},"status":"ok"}"#); }
        f.on("PUT", "/collections/docs/points", 200, r#"{"result":{"operation_id":2,"status":"completed"},"status":"ok"}"#);
        let mut c = cfg("qdrant", &f.addr, "", "t-qdrant");
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "qk").await.unwrap();
        assert_eq!(f.last("GET", "/collections").unwrap().header("api-key"), Some("qk"), "the key in api-key");
        assert_eq!(d.databases().await.unwrap(), vec!["default"]);
        let t = d.tables("default").await.unwrap();
        assert_eq!((t[0].name.as_str(), t[0].kind.as_str(), t[0].rows), ("docs", "collection", Some(3)));
        let ds = d.describe("default", "docs").await.unwrap();
        assert_eq!(ds.columns.iter().map(|c| (c.name.as_str(), c.ty.as_str(), c.key.as_str())).collect::<Vec<_>>(), vec![("id", "id", "PRI"), ("city", "keyword", ""), ("vector", "vector(4) Cosine", "")]);
        assert_eq!(ds.indexes[0].columns, vec!["city"]); assert!(ds.ddl.contains("\"points_count\": 3"));
        // a page: the filter as Qdrant's JSON, one more record than shown
        let flt = r#"{"must":[{"key":"city","match":{"value":"London"}}]}"#;
        let r = d.page("default", "docs", flt, None, 0, 1).await.unwrap();
        let b = f.last("POST", "/collections/docs/points/scroll").unwrap().json();
        assert_eq!((b["limit"].as_u64(), b["with_vector"].as_bool(), &b["filter"]["must"][0]["key"]), (Some(2), Some(true), &json!("city")));
        assert_eq!(names(&r), vec!["id", "city", "n", "vector"]);
        assert_eq!((r.key_col, r.more, r.rows.len()), (Some(0), true, 1));
        assert_eq!(r.rows[0][3].as_deref(), Some("[4] 0.100, 0.200, 0.300 …"));
        assert!(r.docs[0].contains("\"payload\"") && r.docs[0].contains("\"dims\": 4"));
        // past the first page: skipped by next_page_offset, without payloads or vectors
        d.page("default", "docs", "", None, 2, 5).await.unwrap();
        let rs: Vec<Value> = f.requests().iter().filter(|r| r.route() == "/collections/docs/points/scroll").map(|r| r.json()).collect();
        let n = rs.len();
        assert_eq!((rs[n - 2]["limit"].as_u64(), rs[n - 2]["with_payload"].as_bool()), (Some(2), Some(false)));
        assert_eq!((rs[n - 1]["offset"].as_u64(), rs[n - 1]["limit"].as_u64()), (Some(3), Some(6)));
        assert_eq!(d.count("default", "docs", flt).await.unwrap(), 7);
        assert_eq!(f.last("POST", "/collections/docs/points/count").unwrap().json()["exact"], true);
        // searches
        let r = d.search("default", "docs", &q("", Some(vec![0.1, 0.2, 0.3, 0.4]), None, flt)).await.unwrap();
        assert_eq!((names(&r)[0], r.cols[0].ty.as_str(), r.key_col), ("score", "float", Some(1)));
        assert_eq!(r.rows[0][0].as_deref(), Some("0.93"));
        let b = f.last("POST", "/collections/docs/points/query").unwrap().json();
        assert_eq!((b["limit"].as_u64(), b["query"].as_array().map(|a| a.len()), b["with_payload"].as_bool()), (Some(10), Some(4), Some(true)));
        d.search("default", "docs", &q("", None, Some("1"), "")).await.unwrap();
        assert_eq!(f.last("POST", "/collections/docs/points").unwrap().json()["ids"], json!([1]), "a numeric id stays a number");
        assert_eq!(f.last("POST", "/collections/docs/points/query").unwrap().json()["query"], json!([1.0, 0.0, 0.0, 0.0]), "the record's own vector");
        assert_eq!(d.search("default", "docs", &q("red shoes", None, None, "")).await.err().unwrap(), TEXT_NEEDS);
        let e = embedder(&mut c).await;
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "qk").await.unwrap();
        d.search("default", "docs", &q("red shoes", None, None, "")).await.unwrap();
        assert_eq!(e.last("POST", "/v1/embeddings").unwrap().header("authorization"), Some("Bearer ekey"));
        assert_eq!(f.last("POST", "/collections/docs/points/query").unwrap().json()["query"], json!([0.5, 0.25, 0.125, 1.0]));
        // the console
        let r = d.run("collections", 100, 0).await.unwrap();
        assert_eq!(r.rows, vec![vec![Some("docs".into()), Some("3".into())]]);
        d.run(r#"search docs {"vector": [0.1, 0.2, 0.3, 0.4], "limit": 3}"#, 100, 0).await.unwrap();
        assert_eq!(f.last("POST", "/collections/docs/points/query").unwrap().json()["limit"], 3);
        let r = d.run(r#"upsert docs {"id": 5, "vector": [1, 2, 3, 4], "metadata": {"city": "Rome"}}"#, 100, 0).await.unwrap();
        assert_eq!(r.affected, 1);
        let w = f.last("PUT", "/collections/docs/points").unwrap();
        assert_eq!((w.query("wait").as_deref(), &w.json()["points"][0]["payload"]["city"], &w.json()["points"][0]["id"]), (Some("true"), &json!("Rome"), &json!(5)));
        assert_eq!(d.run(r#"delete docs {"ids": [5]}"#, 100, 0).await.unwrap().affected, 1);
        assert_eq!(f.last("POST", "/collections/docs/points/delete").unwrap().json()["points"], json!([5]));
        let r = d.run("GET /collections", 100, 0).await.unwrap();
        assert_eq!((names(&r), r.rows.len()), (vec!["name"], 1), "the API's own answer as rows");
        // the grid's changes
        let ch = |op: &str, key: Option<&str>, v: Value| Change { op: op.into(), key: key.map(str::to_string), values: v.as_object().cloned().unwrap() };
        assert_eq!(d.change("default", "docs", &ch("save", Some("1"), json!({"city": "Oslo", "n": null}))).await.unwrap(), 1);
        assert_eq!(f.last("POST", "/collections/docs/points/payload").unwrap().json(), json!({"payload": {"city": "Oslo"}, "points": [1]}));
        assert_eq!(f.last("POST", "/collections/docs/points/payload/delete").unwrap().json(), json!({"keys": ["n"], "points": [1]}));
        d.change("default", "docs", &ch("save", None, json!({"id": 9, "vector": [1, 1, 1, 1], "metadata": {"city": "Bern"}}))).await.unwrap();
        assert_eq!(f.last("PUT", "/collections/docs/points").unwrap().json()["points"][0]["id"], 9);
        d.change("default", "docs", &ch("delete", Some("9"), json!({}))).await.unwrap();
        assert_eq!(f.last("POST", "/collections/docs/points/delete").unwrap().json()["points"], json!([9]));
        assert_eq!(d.read(r#"upsert docs {"id": 1, "vector": [1, 2, 3, 4]}"#, 10, 5).await.err().unwrap(), "Not a read (UPSERT): it needs permission to change data");
        assert!(d.read("count docs", 10, 5).await.is_ok());
        assert_eq!(d.explain("search docs {}").await.err().unwrap(), "Vector databases have no query plan");
        // a refused key, plainly
        let g = Fake::start().await; g.on("GET", "/collections", 401, r#"{"status":{"error":"Invalid api-key"}}"#);
        let e = Vector::connect(&cfg("qdrant", &g.addr, "", "t-q2"), "127.0.0.1", g.port, "bad-key").await.err().unwrap();
        assert!(e.contains("refused") && e.contains("Invalid api-key") && !e.contains("bad-key"), "{e}");
    }

    #[tokio::test]
    async fn chroma() {
        let f = Fake::start().await;
        let p = "/api/v2/tenants/default_tenant/databases/default_database";
        f.on("GET", "/api/v2/auth/identity", 200, r#"{"user_id":"","tenant":"default_tenant","databases":["default_database"]}"#);
        f.on("GET", "/api/v2/tenants/default_tenant/databases", 200, r#"[{"id":"d1","name":"default_database","tenant":"default_tenant"}]"#);
        f.on("GET", &format!("{p}/collections"), 200, r#"[{"id":"c1","name":"notes","metadata":null,"dimension":3}]"#);
        f.on("GET", &format!("{p}/collections/notes"), 200, r#"{"id":"c1","name":"notes","metadata":null,"dimension":3,"configuration_json":{"hnsw":{"space":"cosine"}}}"#);
        f.on("GET", &format!("{p}/collections/c1/count"), 200, "2");
        f.on("POST", &format!("{p}/collections/c1/get"), 200, r#"{"ids":["a","b"],"embeddings":[[0.1,0.2,0.3],[0.4,0.5,0.6]],"metadatas":[{"k":1},null],"documents":["hello",null],"include":["metadatas","documents","embeddings"]}"#);
        f.on("POST", &format!("{p}/collections/c1/query"), 200, r#"{"ids":[["a"]],"distances":[[0.12]],"metadatas":[[{"k":1}]],"documents":[["hello"]],"embeddings":[[[0.1,0.2,0.3]]],"include":["distances"]}"#);
        for w in ["upsert", "update", "delete"] { f.on("POST", &format!("{p}/collections/c1/{w}"), 200, "{}"); }
        let mut c = cfg("chroma", &f.addr, "", "t-chroma");
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "ck").await.unwrap();
        let id = f.last("GET", "/api/v2/auth/identity").unwrap();
        assert_eq!((id.header("x-chroma-token"), id.header("authorization")), (Some("ck"), Some("Bearer ck")));
        assert_eq!(d.databases().await.unwrap(), vec!["default_database"]);
        let t = d.tables("default_database").await.unwrap();
        assert_eq!((t[0].name.as_str(), t[0].rows), ("notes", Some(2)));
        let ds = d.describe("default", "notes").await.unwrap();
        assert_eq!(ds.columns.iter().map(|c| (c.name.as_str(), c.ty.as_str())).collect::<Vec<_>>(), vec![("id", "id"), ("document", "string"), ("k", "int"), ("vector", "vector(3) cosine")], "the fields of a sample");
        let r = d.page("default_database", "notes", r#"{"k": {"$gte": 1}}"#, None, 10, 1).await.unwrap();
        let b = f.last("POST", &format!("{p}/collections/c1/get")).unwrap().json();
        assert_eq!((b["limit"].as_u64(), b["offset"].as_u64(), &b["where"]["k"]["$gte"]), (Some(2), Some(10), &json!(1)));
        assert_eq!(names(&r), vec!["id", "k", "document", "vector"]);
        assert_eq!((r.key_col, r.more), (Some(0), true));
        assert_eq!(r.rows[0], vec![Some("a".into()), Some("1".into()), Some("hello".into()), Some("[3] 0.100, 0.200, 0.300".into())]);
        assert!(r.docs[0].contains("\"document\": \"hello\"") && r.docs[0].contains("\"metadata\""));
        assert_eq!(d.count("default_database", "notes", "").await.unwrap(), 2);
        assert_eq!(d.count("default_database", "notes", r#"{"k": 1}"#).await.unwrap(), 2, "a filtered count: the matching ids");
        assert_eq!(f.last("POST", &format!("{p}/collections/c1/get")).unwrap().json()["include"], json!([]));
        let r = d.search("default_database", "notes", &q("", Some(vec![0.1, 0.2, 0.3]), None, r#"{"k": 1}"#)).await.unwrap();
        assert_eq!((r.rows[0][0].as_deref(), r.rows[0][1].as_deref()), (Some("0.12"), Some("a")));
        let b = f.last("POST", &format!("{p}/collections/c1/query")).unwrap().json();
        assert_eq!((b["n_results"].as_u64(), b["query_embeddings"][0].as_array().map(|a| a.len()), &b["where"]), (Some(10), Some(3), &json!({"k": 1})));
        d.search("default_database", "notes", &q("", None, Some("a"), "")).await.unwrap();
        assert_eq!(f.last("POST", &format!("{p}/collections/c1/get")).unwrap().json()["ids"], json!(["a"]));
        assert_eq!(d.search("default_database", "notes", &q("red shoes", None, None, "")).await.err().unwrap(), TEXT_NEEDS);
        let _e = embedder(&mut c).await;
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "ck").await.unwrap();
        d.search("default_database", "notes", &q("red shoes", None, None, "")).await.unwrap();
        assert_eq!(f.last("POST", &format!("{p}/collections/c1/query")).unwrap().json()["query_embeddings"], json!([[0.5, 0.25, 0.125, 1.0]]));
        d.tables("default_database").await.unwrap();
        assert_eq!(d.run(r#"upsert notes [{"id": "x", "vector": [1, 2, 3], "metadata": {"k": 2}, "document": "doc"}, {"id": "y", "vector": [3, 2, 1]}]"#, 10, 0).await.unwrap().affected, 2);
        let b = f.last("POST", &format!("{p}/collections/c1/upsert")).unwrap().json();
        assert_eq!(b, json!({"ids": ["x", "y"], "embeddings": [[1.0, 2.0, 3.0], [3.0, 2.0, 1.0]], "metadatas": [{"k": 2}, null], "documents": ["doc", null]}));
        d.run(r#"delete notes {"ids": ["x"]}"#, 10, 0).await.unwrap();
        assert_eq!(f.last("POST", &format!("{p}/collections/c1/delete")).unwrap().json(), json!({"ids": ["x"]}));
        assert_eq!(d.run("get notes {\"ids\": [\"a\"]}", 10, 0).await.unwrap().rows.len(), 2, "what the database answers");
        d.change("default_database", "notes", &Change { op: "save".into(), key: Some("a".into()), values: json!({"k": null, "x": 2}).as_object().cloned().unwrap() }).await.unwrap();
        assert_eq!(f.last("POST", &format!("{p}/collections/c1/update")).unwrap().json(), json!({"ids": ["a"], "metadatas": [{"k": null, "x": 2}]}), "a null removes the field");
        d.change("default_database", "notes", &Change { op: "save".into(), key: None, values: json!({"id": "n1", "vector": [1, 1, 1]}).as_object().cloned().unwrap() }).await.unwrap();
        assert_eq!(f.last("POST", &format!("{p}/collections/c1/upsert")).unwrap().json()["ids"], json!(["n1"]));
        d.change("default_database", "notes", &Change { op: "delete".into(), key: Some("n1".into()), ..Default::default() }).await.unwrap();
        assert_eq!(f.last("POST", &format!("{p}/collections/c1/delete")).unwrap().json(), json!({"ids": ["n1"]}));
        let r = d.run("GET /api/v2/tenants/default_tenant/databases", 10, 0).await.unwrap();
        assert!(names(&r).contains(&"name"));
    }

    #[tokio::test]
    async fn weaviate() {
        let f = Fake::start().await;
        let class = r#"{"class":"Article","vectorizer":"none","properties":[{"name":"title","dataType":["text"]},{"name":"wordCount","dataType":["int"]},{"name":"author","dataType":["Person"]}],"vectorIndexType":"hnsw","vectorIndexConfig":{"distance":"cosine"}}"#;
        f.on("GET", "/v1/schema", 200, &format!(r#"{{"classes":[{class}]}}"#));
        f.on("GET", "/v1/schema/Article", 200, class);
        f.on("GET", "/v1/schema/Doc", 200, r#"{"class":"Doc","vectorizer":"text2vec-openai","properties":[{"name":"body","dataType":["text"]}]}"#);
        f.on("POST", "/v1/graphql", 200, r#"{"data":{"Get":{"Article":[{"title":"A","wordCount":10,"_additional":{"id":"6a1c0d5e-0000-4000-8000-000000000001","vector":[0.1,0.2]}},{"title":"B","wordCount":12,"_additional":{"id":"6a1c0d5e-0000-4000-8000-000000000002","vector":[0.3,0.4]}}]}}}"#);
        f.on_if("POST", "/v1/graphql", |r| r.json()["query"].as_str().unwrap_or("").contains("Aggregate"), 200, r#"{"data":{"Aggregate":{"Article":[{"meta":{"count":5}}]}}}"#);
        f.on_if("POST", "/v1/graphql", |r| r.json()["query"].as_str().unwrap_or("").contains("nearVector"), 200, r#"{"data":{"Get":{"Article":[{"title":"A","wordCount":10,"_additional":{"id":"6a1c0d5e-0000-4000-8000-000000000001","distance":0.08,"vector":[0.1,0.2]}}]}}}"#);
        f.on_if("POST", "/v1/graphql", |r| r.json()["query"].as_str().unwrap_or("").contains("nearText"), 200, r#"{"data":{"Get":{"Doc":[{"body":"x","_additional":{"id":"6a1c0d5e-0000-4000-8000-000000000009","distance":0.2,"vector":[1,0]}}]}}}"#);
        let obj = r#"{"class":"Article","id":"6a1c0d5e-0000-4000-8000-000000000001","properties":{"title":"A","wordCount":10},"vector":[0.1,0.2]}"#;
        f.on("GET", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001", 200, obj);
        f.on("PUT", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001", 200, obj);
        f.on("PATCH", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001", 204, "");
        f.on("DELETE", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001", 204, "");
        f.on("POST", "/v1/batch/objects", 200, r#"[{"class":"Article","id":"x","result":{}}]"#);
        f.on("GET", "/v1/meta", 200, r#"{"hostname":"http://[::]:8080","version":"1.30.0"}"#);
        let mut c = cfg("weaviate", &f.addr, "", "t-weaviate");
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "wk").await.unwrap();
        assert_eq!(f.last("GET", "/v1/schema").unwrap().header("authorization"), Some("Bearer wk"));
        let t = d.tables("default").await.unwrap();
        assert_eq!((t[0].name.as_str(), t[0].rows), ("Article", Some(5)), "the counts from one Aggregate");
        let ds = d.describe("default", "Article").await.unwrap();
        assert_eq!(ds.columns.iter().map(|c| (c.name.as_str(), c.ty.as_str())).collect::<Vec<_>>(), vec![("id", "id"), ("title", "text"), ("wordCount", "int"), ("author", "Person"), ("vector", "vector(2) cosine")]);
        let r = d.page("default", "Article", r#"{"path": ["wordCount"], "operator": "GreaterThan", "valueInt": 5}"#, None, 0, 1).await.unwrap();
        let gq = f.last("POST", "/v1/graphql").unwrap().json()["query"].as_str().unwrap().to_string();
        assert!(gq.contains(r#"Article(limit: 2, offset: 0, where: { path: ["wordCount"], operator: GreaterThan, valueInt: 5 })"#), "{gq}");
        assert!(gq.contains("title wordCount _additional { id vector") && !gq.contains("author"), "references are not selected: {gq}");
        assert_eq!(names(&r), vec!["id", "title", "wordCount", "vector"]);
        assert_eq!((r.key_col, r.more, r.rows[0][0].as_deref()), (Some(0), true, Some("6a1c0d5e-0000-4000-8000-000000000001")));
        assert!(r.docs[0].contains("\"properties\""));
        assert_eq!(d.count("default", "Article", r#"{"path": ["title"], "operator": "Equal", "valueText": "A"}"#).await.unwrap(), 5);
        assert!(f.last("POST", "/v1/graphql").unwrap().json()["query"].as_str().unwrap().contains(r#"Aggregate { Article(where: { path: ["title"], operator: Equal, valueText: "A" })"#));
        let r = d.search("default", "Article", &q("", Some(vec![0.1, 0.2]), None, "")).await.unwrap();
        assert_eq!((r.rows[0][0].as_deref(), r.key_col), (Some("0.08"), Some(1)));
        assert!(f.last("POST", "/v1/graphql").unwrap().json()["query"].as_str().unwrap().contains("nearVector: { vector: [0.1,0.2] }, limit: 10"));
        d.search("default", "Article", &q("", None, Some("6a1c0d5e-0000-4000-8000-000000000001"), "")).await.unwrap();
        assert!(f.last("GET", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001").unwrap().path.contains("include=vector"));
        assert_eq!(d.search("default", "Article", &q("red shoes", None, None, "")).await.err().unwrap(), TEXT_NEEDS, "no vectorizer, no embedding model");
        let r = d.search("default", "Doc", &q("red shoes", None, None, "")).await.unwrap();
        assert_eq!(r.rows[0][1].as_deref(), Some("6a1c0d5e-0000-4000-8000-000000000009"), "the class's own vectorizer: nearText");
        let _e = embedder(&mut c).await;
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "wk").await.unwrap();
        d.search("default", "Article", &q("red shoes", None, None, "")).await.unwrap();
        assert!(f.last("POST", "/v1/graphql").unwrap().json()["query"].as_str().unwrap().contains("nearVector: { vector: [0.5,0.25,0.125,1.0] }"));
        assert_eq!(d.run(r#"upsert Article {"id": "6a1c0d5e-0000-4000-8000-000000000003", "vector": [1, 0], "properties": {"title": "C"}}"#, 10, 0).await.unwrap().affected, 1);
        assert_eq!(f.last("POST", "/v1/batch/objects").unwrap().json()["objects"][0], json!({"class": "Article", "id": "6a1c0d5e-0000-4000-8000-000000000003", "properties": {"title": "C"}, "vector": [1.0, 0.0]}));
        d.run(r#"delete Article {"ids": ["6a1c0d5e-0000-4000-8000-000000000001"]}"#, 10, 0).await.unwrap();
        assert!(f.last("DELETE", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001").is_some());
        let r = d.run("GET /v1/meta", 10, 0).await.unwrap();
        assert_eq!(r.rows[0][1].as_deref(), Some("1.30.0"));
        let id = Some("6a1c0d5e-0000-4000-8000-000000000001".to_string());
        d.change("default", "Article", &Change { op: "save".into(), key: id.clone(), values: json!({"title": "Z"}).as_object().cloned().unwrap() }).await.unwrap();
        assert_eq!(f.last("PATCH", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001").unwrap().json(), json!({"class": "Article", "properties": {"title": "Z"}}));
        d.change("default", "Article", &Change { op: "save".into(), key: id.clone(), values: json!({"title": "Z", "wordCount": null}).as_object().cloned().unwrap() }).await.unwrap();
        assert_eq!(f.last("PUT", "/v1/objects/Article/6a1c0d5e-0000-4000-8000-000000000001").unwrap().json()["properties"], json!({"title": "Z"}), "a null removes the property (the object written again)");
        d.change("default", "Article", &Change { op: "save".into(), key: None, values: json!({"vector": [0, 1], "properties": {"title": "N"}}).as_object().cloned().unwrap() }).await.unwrap();
        let o = f.last("POST", "/v1/batch/objects").unwrap().json()["objects"][0].clone();
        assert!(o["id"].as_str().is_some_and(|i| i.len() == 36), "a new record gets a UUID");
        d.change("default", "Article", &Change { op: "delete".into(), key: id, ..Default::default() }).await.unwrap();
    }

    #[tokio::test]
    async fn milvus() {
        let f = Fake::start().await;
        let ok = |d: &str| format!(r#"{{"code":0,"data":{d}}}"#);
        f.on("POST", "/v2/vectordb/collections/list", 200, &ok(r#"["books"]"#));
        f.on("POST", "/v2/vectordb/databases/list", 200, &ok(r#"["default","shop"]"#));
        f.on("POST", "/v2/vectordb/collections/get_stats", 200, &ok(r#"{"rowCount":"12"}"#));
        f.on("POST", "/v2/vectordb/collections/describe", 200, &ok(r#"{"collectionName":"books","fields":[{"name":"book_id","type":"Int64","primaryKey":true},{"name":"emb","type":"FloatVector","params":[{"key":"dim","value":"4"}]},{"name":"title","type":"VarChar"}],"indexes":[{"fieldName":"emb","indexName":"emb_idx","metricType":"COSINE"}]}"#));
        f.on("POST", "/v2/vectordb/entities/query", 200, &ok(r#"[{"book_id":1,"title":"Dune","emb":[0.1,0.2,0.3,0.4],"year":1965},{"book_id":2,"title":"Emma","emb":[0.5,0.6,0.7,0.8]}]"#));
        f.on_if("POST", "/v2/vectordb/entities/query", |r| r.json()["outputFields"] == json!(["count(*)"]), 200, &ok(r#"[{"count(*)":12}]"#));
        f.on("POST", "/v2/vectordb/entities/search", 200, &ok(r#"[{"book_id":1,"distance":0.95,"title":"Dune","emb":[0.1,0.2,0.3,0.4]}]"#));
        f.on("POST", "/v2/vectordb/entities/upsert", 200, &ok(r#"{"upsertCount":1,"upsertIds":[5]}"#));
        f.on("POST", "/v2/vectordb/entities/delete", 200, &ok("{}"));
        let mut c = cfg("milvus", &f.addr, "root", "t-milvus");
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "Milvus").await.unwrap();
        assert_eq!(f.last("POST", "/v2/vectordb/collections/list").unwrap().header("authorization"), Some("Bearer root:Milvus"), "user:password as the token");
        assert_eq!(d.databases().await.unwrap(), vec!["default", "shop"]);
        let t = d.tables("default").await.unwrap();
        assert_eq!((t[0].name.as_str(), t[0].rows), ("books", Some(12)));
        assert_eq!(f.last("POST", "/v2/vectordb/collections/get_stats").unwrap().json(), json!({"dbName": "default", "collectionName": "books"}));
        let ds = d.describe("default", "books").await.unwrap();
        assert_eq!(ds.columns.iter().map(|c| (c.name.as_str(), c.ty.as_str())).collect::<Vec<_>>(), vec![("id", "id"), ("title", "VarChar"), ("vector", "vector(4) COSINE")]);
        assert!(ds.columns[0].comment.contains("book_id")); assert_eq!(ds.indexes[0].name, "emb_idx");
        let r = d.page("default", "books", "year > 1900", None, 0, 1).await.unwrap();
        let b = f.last("POST", "/v2/vectordb/entities/query").unwrap().json();
        assert_eq!(b, json!({"dbName": "default", "collectionName": "books", "filter": "year > 1900", "limit": 2, "offset": 0, "outputFields": ["*"]}));
        assert_eq!(names(&r), vec!["id", "title", "year", "vector"]);
        assert_eq!((r.key_col, r.more, r.rows[0][0].as_deref(), r.rows[0][3].as_deref()), (Some(0), true, Some("1"), Some("[4] 0.100, 0.200, 0.300 …")));
        assert_eq!(d.count("default", "books", "year > 1900").await.unwrap(), 12);
        let r = d.search("default", "books", &q("", Some(vec![0.1, 0.2, 0.3, 0.4]), None, "year > 1900")).await.unwrap();
        assert_eq!((r.rows[0][0].as_deref(), r.rows[0][1].as_deref()), (Some("0.95"), Some("1")));
        let b = f.last("POST", "/v2/vectordb/entities/search").unwrap().json();
        assert_eq!((&b["annsField"], &b["limit"], &b["filter"], b["data"][0].as_array().map(|a| a.len())), (&json!("emb"), &json!(10), &json!("year > 1900"), Some(4)));
        d.search("default", "books", &q("", None, Some("1"), "")).await.unwrap();
        assert!(f.requests().iter().any(|r| r.route() == "/v2/vectordb/entities/query" && r.json()["filter"] == "book_id in [1]"), "the record's vector first");
        assert_eq!(d.search("default", "books", &q("red shoes", None, None, "")).await.err().unwrap(), TEXT_NEEDS);
        let _e = embedder(&mut c).await;
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "Milvus").await.unwrap();
        d.search("default", "books", &q("red shoes", None, None, "")).await.unwrap();
        assert_eq!(f.last("POST", "/v2/vectordb/entities/search").unwrap().json()["data"], json!([[0.5, 0.25, 0.125, 1.0]]));
        assert_eq!(d.run(r#"upsert books {"id": 5, "vector": [1, 2, 3, 4], "metadata": {"title": "Ubik"}}"#, 10, 0).await.unwrap().affected, 1);
        assert_eq!(f.last("POST", "/v2/vectordb/entities/upsert").unwrap().json()["data"][0], json!({"title": "Ubik", "book_id": 5, "emb": [1.0, 2.0, 3.0, 4.0]}));
        d.run(r#"delete books {"ids": [5]}"#, 10, 0).await.unwrap();
        assert_eq!(f.last("POST", "/v2/vectordb/entities/delete").unwrap().json()["filter"], "book_id in [5]");
        let r = d.run("POST /v2/vectordb/collections/list {}", 10, 0).await.unwrap();
        assert_eq!(r.rows[0][0].as_deref(), Some("books"), "Milvus' data opened");
        // changes: read, changed, upserted
        d.change("default", "books", &Change { op: "save".into(), key: Some("1".into()), values: json!({"year": null, "title": "Dune!"}).as_object().cloned().unwrap() }).await.unwrap();
        assert_eq!(f.last("POST", "/v2/vectordb/entities/upsert").unwrap().json()["data"][0], json!({"title": "Dune!", "book_id": 1, "emb": [0.1, 0.2, 0.3, 0.4]}));
        d.change("default", "books", &Change { op: "delete".into(), key: Some("1".into()), ..Default::default() }).await.unwrap();
        assert_eq!(f.last("POST", "/v2/vectordb/entities/delete").unwrap().json()["filter"], "book_id in [1]");
        // Milvus' errors come with status 200 and a code
        let g = Fake::start().await; g.on("POST", "/v2/vectordb/collections/list", 200, r#"{"code":1800,"message":"user hasn't authenticated"}"#);
        let e = Vector::connect(&cfg("milvus", &g.addr, "root", "t-m2"), "127.0.0.1", g.port, "wrongpw").await.err().unwrap();
        assert!(e.contains("refused") && !e.contains("wrongpw"), "{e}");
    }

    #[tokio::test]
    async fn pinecone() {
        let f = Fake::start().await;
        let a = f.addr.clone();
        f.on("GET", "/indexes", 200, &format!(r#"{{"indexes":[{{"name":"idx","dimension":3,"metric":"cosine","host":"{a}","status":{{"ready":true}}}}]}}"#));
        f.on("GET", "/indexes/idx", 200, &format!(r#"{{"name":"idx","dimension":3,"metric":"cosine","host":"{a}","spec":{{"serverless":{{"cloud":"aws","region":"us-east-1"}}}}}}"#));
        f.on("GET", "/indexes/books", 200, &format!(r#"{{"name":"books","dimension":1024,"metric":"cosine","host":"{a}","embed":{{"model":"multilingual-e5-large","field_map":{{"text":"chunk_text"}}}}}}"#));
        f.on("POST", "/describe_index_stats", 200, r#"{"namespaces":{"":{"vectorCount":3}},"dimension":3,"totalVectorCount":3}"#);
        f.on("GET", "/vectors/list", 200, r#"{"vectors":[{"id":"a"},{"id":"b"}],"pagination":{"next":"t1"},"namespace":""}"#);
        f.on_if("GET", "/vectors/list", |r| r.query("paginationToken").as_deref() == Some("t1"), 200, r#"{"vectors":[{"id":"c"}],"namespace":""}"#);
        f.on("GET", "/vectors/fetch", 200, r#"{"vectors":{"b":{"id":"b","values":[0.1,0.2,0.3],"metadata":{"genre":"drama"}},"a":{"id":"a","values":[1,0,0],"metadata":{"genre":"comedy"}}},"namespace":""}"#);
        f.on("POST", "/vectors/fetch_by_metadata", 200, r#"{"vectors":{"a":{"id":"a","values":[1,0,0],"metadata":{"genre":"comedy"}},"b":{"id":"b","values":[0.1,0.2,0.3],"metadata":{"genre":"drama"}}},"namespace":""}"#);
        f.on("POST", "/query", 200, r#"{"matches":[{"id":"a","score":0.99,"values":[1,0,0],"metadata":{"genre":"comedy"}}],"namespace":""}"#);
        f.on("POST", "/records/namespaces/__default__/search", 200, r#"{"result":{"hits":[{"_id":"r1","_score":0.8,"fields":{"chunk_text":"red shoes on sale"}}]},"usage":{"read_units":1}}"#);
        for p in ["/vectors/update", "/vectors/delete"] { f.on("POST", p, 200, "{}"); }
        f.on("POST", "/vectors/upsert", 200, r#"{"upsertedCount":1}"#);
        let mut c = cfg("pinecone", &f.addr, "", "t-pinecone");
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "pk").await.unwrap();
        let h = f.last("GET", "/indexes").unwrap();
        assert_eq!((h.header("api-key"), h.header("x-pinecone-api-version")), (Some("pk"), Some(PINECONE_API)));
        let t = d.tables("default").await.unwrap();
        assert_eq!((t[0].name.as_str(), t[0].rows), ("idx", Some(3)));
        let ds = d.describe("default", "idx").await.unwrap();
        assert_eq!(ds.columns.iter().map(|c| (c.name.as_str(), c.ty.as_str())).collect::<Vec<_>>(), vec![("id", "id"), ("genre", "string"), ("vector", "vector(3) cosine")]);
        // a page: ids listed in order (following pagination), then the page's fetched
        let r = d.page("default", "idx", "", None, 1, 1).await.unwrap();
        assert_eq!(f.last("GET", "/vectors/fetch").unwrap().queries("ids"), vec!["b"]);
        assert_eq!((r.rows[0][0].as_deref(), r.more, r.key_col), (Some("b"), true, Some(0)));
        assert_eq!(names(&r), vec!["id", "genre", "vector"]);
        assert!(r.docs[0].contains("\"metadata\"") && r.docs[0].contains("\"dims\": 3"));
        let r = d.page("default", "idx", r#"{"genre": {"$eq": "drama"}}"#, None, 0, 1).await.unwrap();
        assert_eq!(f.last("POST", "/vectors/fetch_by_metadata").unwrap().json(), json!({"filter": {"genre": {"$eq": "drama"}}, "limit": 2}));
        assert!(r.more && r.rows.len() == 1);
        assert_eq!(d.count("default", "idx", "").await.unwrap(), 3);
        let r = d.search("default", "idx", &q("", Some(vec![1.0, 0.0, 0.0]), None, r#"{"genre": "comedy"}"#)).await.unwrap();
        assert_eq!((r.rows[0][0].as_deref(), r.rows[0][1].as_deref()), (Some("0.99"), Some("a")));
        assert_eq!(f.last("POST", "/query").unwrap().json(), json!({"vector": [1.0, 0.0, 0.0], "topK": 10, "includeValues": true, "includeMetadata": true, "filter": {"genre": "comedy"}}));
        d.search("default", "idx", &q("", None, Some("a"), "")).await.unwrap();
        assert_eq!(f.last("GET", "/vectors/fetch").unwrap().queries("ids"), vec!["a"]);
        assert_eq!(d.search("default", "idx", &q("red shoes", None, None, "")).await.err().unwrap(), TEXT_NEEDS);
        // an index with an integrated model: Pinecone embeds the text itself
        let r = d.search("default", "books", &q("red shoes", None, None, "")).await.unwrap();
        assert_eq!(f.last("POST", "/records/namespaces/__default__/search").unwrap().json(), json!({"query": {"inputs": {"text": "red shoes"}, "top_k": 10}}));
        assert_eq!((r.rows[0][1].as_deref(), r.rows[0][2].as_deref()), (Some("r1"), Some("red shoes on sale")));
        let _e = embedder(&mut c).await;
        let mut d = Vector::connect(&c, "127.0.0.1", f.port, "pk").await.unwrap();
        d.search("default", "idx", &q("red shoes", None, None, "")).await.unwrap();
        assert_eq!(f.last("POST", "/query").unwrap().json()["vector"], json!([0.5, 0.25, 0.125, 1.0]));
        assert_eq!(d.run(r#"upsert idx {"id": "z", "values": [1, 2, 3], "metadata": {"genre": "noir"}}"#, 10, 0).await.unwrap().affected, 1);
        assert_eq!(f.last("POST", "/vectors/upsert").unwrap().json(), json!({"vectors": [{"id": "z", "values": [1.0, 2.0, 3.0], "metadata": {"genre": "noir"}}]}));
        d.run(r#"delete idx {"filter": {"genre": "noir"}}"#, 10, 0).await.unwrap();
        assert_eq!(f.last("POST", "/vectors/delete").unwrap().json(), json!({"filter": {"genre": "noir"}}));
        let r = d.run("GET /indexes", 10, 0).await.unwrap();
        assert!(names(&r).contains(&"host"));
        d.change("default", "idx", &Change { op: "save".into(), key: Some("a".into()), values: json!({"genre": "satire"}).as_object().cloned().unwrap() }).await.unwrap();
        assert_eq!(f.last("POST", "/vectors/update").unwrap().json(), json!({"id": "a", "setMetadata": {"genre": "satire"}}));
        d.change("default", "idx", &Change { op: "save".into(), key: Some("a".into()), values: json!({"genre": null}).as_object().cloned().unwrap() }).await.unwrap();
        assert_eq!(f.last("POST", "/vectors/upsert").unwrap().json(), json!({"vectors": [{"id": "a", "values": [1.0, 0.0, 0.0]}]}), "a removed field: the record written again without it");
        d.change("default", "idx", &Change { op: "delete".into(), key: Some("a".into()), ..Default::default() }).await.unwrap();
        assert_eq!(f.last("POST", "/vectors/delete").unwrap().json(), json!({"ids": ["a"]}));
    }

    #[test]
    fn commands_are_classified() {
        let k = |t: &str| { let s = classify(t); (s.kind, s.verb, s.no_where) };
        for t in ["collections", "info docs", "count docs {}", "get docs {\"ids\": [1]}", "search docs {\"text\": \"x\"}", "GET /collections"] { assert_eq!(k(t).0, Kind::Read, "{t}"); }
        assert_eq!(k("upsert docs {\"id\": 1, \"vector\": [1]}"), (Kind::Write, "UPSERT".into(), false));
        assert_eq!(k("delete docs {\"ids\": [1]}"), (Kind::Write, "DELETE".into(), false));
        assert_eq!(k("delete docs {\"filter\": {}}"), (Kind::Write, "DELETE".into(), true), "an empty filter deletes everything");
        assert_eq!(k("delete docs").2, true);
        assert_eq!(k("POST /collections/docs/points/search {}").0, Kind::Write, "the API's own POST: not known, so a change");
        assert_eq!(k("create docs {\"dims\": 3}").0, Kind::Schema);
        assert_eq!(k("drop docs").0, Kind::Schema);
        assert_eq!(k("DELETE /collections/docs").0, Kind::Schema);
        assert_eq!(k("count docs\ndrop docs").0, Kind::Schema, "several lines: the strongest");
    }

    #[test]
    fn graphql_where_and_api_answers() {
        let w: Value = serde_json::from_str(r#"{"operator": "And", "operands": [{"path": ["a"], "operator": "Equal", "valueText": "x"}, {"path": ["n"], "operator": "LessThan", "valueInt": 3}]}"#).unwrap();
        assert_eq!(gql_value(&w, ""), r#"{ operator: And, operands: [{ path: ["a"], operator: Equal, valueText: "x" }, { path: ["n"], operator: LessThan, valueInt: 3 }] }"#);
        let r = json_rows(&json!({"result": {"collections": [{"name": "a"}, {"name": "b"}]}, "status": "ok", "time": 0.1}), 10);
        assert_eq!((names(&r), r.rows.len()), (vec!["name"], 2));
        let r = json_rows(&json!({"version": "1.2", "ok": true}), 10);
        assert_eq!(r.rows, vec![vec![Some("1.2".into()), Some("true".into())]]);
        assert_eq!(preview(&[0.0123, -0.3412, 0.0871, 0.5]), "[4] 0.012, -0.341, 0.087 …");
    }
}
