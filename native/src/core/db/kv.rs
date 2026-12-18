//! (0.14.0) Redis and Valkey, as RedisInsight's Browser shows them: databases db0…dbN, keys grouped by the prefix before
//! their first ':' (a group is a MATCH pattern such as "user:*"), each key with its type, TTL, size and value (shown and
//! edited by type), and Redis commands in redis-cli syntax in the console. Keys are walked with SCAN (never KEYS), a
//! page reads its values in two pipelined round trips, and every call has a 15 s limit.
use super::config::DbConn;
use super::driver::{Change, Col, Column, Describe, Rows, TableInfo};
use super::safety::{Kind, Statement};
use redis::{aio::MultiplexedConnection, ConnectionAddr, ConnectionInfo, IntoConnectionInfo, RedisError, Value};
use serde_json::{json, Map, Value as J};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

/// Connecting and every command: no answer within this is an error.
const LIMIT: Duration = Duration::from_secs(15);
/// A record's JSON (the JSON view and the editor) stops here.
const DOC_CAP: usize = 256 * 1024;
/// Keys looked at to make the key groups.
const GROUP_SCAN: usize = 20_000;
/// Keys looked at for a page or a count.
const PAGE_SCAN: usize = 200_000;
/// SCAN's COUNT.
const SCAN_COUNT: usize = 1000;
/// Elements of a hash, list, set or sorted set read for its JSON.
const ELEMS: usize = 1000;
/// Elements shown in the value column.
const PREVIEW: usize = 50;
const CUT: &str = "…(cut)";

pub struct Kv {
    /// where and how to connect (address, TLS, user, password); each database index gets its own connection from it
    info: ConnectionInfo,
    /// one multiplexed connection per database index, opened when first used (SELECT never changes a shared one)
    conns: HashMap<i64, MultiplexedConnection>,
    /// the console's database: the connection's own, then the last browsed, or a SELECT typed in the console
    pub(crate) cur: i64,
}

/// The database index of "", "3" or "db3".
pub fn db_index(s: &str) -> Result<i64, String> {
    let t = s.trim();
    if t.is_empty() { return Ok(0) }
    // (review 0.14.0) by characters: a name with an accent never cuts a letter in two
    let n = if t.len() > 2 && t.get(..2).is_some_and(|p| p.eq_ignore_ascii_case("db")) { &t[2..] } else { t };
    n.parse::<i64>().ok().filter(|n| *n >= 0).ok_or_else(|| format!("Not a database number: {t} (for example db0 or 3)"))
}

/// Where and how to connect: `cfg.host` is a host name or a whole redis:// / rediss:// address (its user, password and
/// database used); `host`/`port` are where it is reached (the SSH tunnel's local end, or the address itself).
fn conn_info(cfg: &DbConn, host: &str, port: u16, pass: &str) -> Result<ConnectionInfo, String> {
    let h = cfg.host.trim();
    let url = h.contains("://");
    let info = if url {
        let scheme = h.split("://").next().unwrap_or("").to_lowercase();
        if !["redis", "rediss", "valkey", "valkeys"].contains(&scheme.as_str()) { return Err(format!("The address should start with redis:// or rediss:// (not {scheme}://)")) }
        let i = h.into_connection_info().map_err(|e| format!("That is not a Redis address ({e})"))?;
        // reached elsewhere (a tunnel's local end): the same address kind (TLS or not) at that host and port
        if !host.is_empty() && host != h {
            let addr = match i.addr() { ConnectionAddr::TcpTls { insecure, tls_params, .. } => ConnectionAddr::TcpTls { host: host.to_string(), port, insecure: *insecure, tls_params: tls_params.clone() }, _ => ConnectionAddr::Tcp(host.to_string(), port) };
            i.set_addr(addr)
        } else { i }
    } else {
        (host.to_string(), port).into_connection_info().map_err(|e| e.to_string())?
    };
    let mut r = info.redis_settings().clone();
    if r.username().is_none() && !cfg.user.trim().is_empty() { r = r.set_username(cfg.user.trim()); }
    if r.password().is_none() && !pass.is_empty() { r = r.set_password(pass); }
    // a console's own database first; an address's own /N otherwise wins over the form's database
    let console = cfg.schema.as_deref().filter(|s| !s.trim().is_empty());
    if let Some(s) = console { r = r.set_db(db_index(s)?); } else if !url { r = r.set_db(db_index(&cfg.database)?); }
    Ok(info.set_redis_settings(r))
}

/// Redis errors in plain words, with the server's own text kept (never the password: it is not in them).
fn friendly(e: &RedisError) -> String {
    let m = e.to_string();
    let l = m.to_lowercase();
    if l.contains("wrongpass") || l.contains("noauth") || l.contains("invalid password") || l.contains("invalid username-password") || l.contains("authentication required") { return format!("The database refused the user or password. ({m})") }
    if e.is_connection_refusal() || l.contains("connection refused") || l.contains("os error 61") { return "Nothing answered at that host and port (is the database running? is the port right?)".into() }
    if e.is_timeout() || l.contains("timed out") { return format!("No answer within {} s (the server is busy, or the address is wrong).", LIMIT.as_secs()) }
    m
}

/// A reply as text (None: nil); nested replies as compact JSON.
fn vtext(v: &Value) -> Option<String> {
    match v {
        Value::Nil => None,
        Value::BulkString(b) => Some(String::from_utf8_lossy(b).into_owned()),
        Value::SimpleString(s) => Some(s.clone()),
        Value::Okay => Some("OK".into()),
        Value::Int(i) => Some(i.to_string()),
        Value::Double(d) => Some(d.to_string()),
        Value::Boolean(b) => Some(b.to_string()),
        Value::VerbatimString { text, .. } => Some(text.clone()),
        Value::Attribute { data, .. } => vtext(data),
        other => Some(vjson(other).to_string()),
    }
}
/// A reply as JSON.
fn vjson(v: &Value) -> J {
    match v {
        Value::Nil => J::Null,
        Value::Int(i) => json!(i),
        Value::Double(d) => json!(d),
        Value::Boolean(b) => J::Bool(*b),
        Value::Array(a) | Value::Set(a) => J::Array(a.iter().map(vjson).collect()),
        Value::Push { data, .. } => J::Array(data.iter().map(vjson).collect()),
        Value::Map(m) => J::Object(m.iter().map(|(k, v)| (vtext(k).unwrap_or_default(), vjson(v))).collect()),
        Value::Attribute { data, .. } => vjson(data),
        Value::ServerError(e) => J::String(format!("(error) {e}")),
        #[allow(unreachable_patterns)]
        other => match other { Value::BulkString(_) | Value::SimpleString(_) | Value::Okay | Value::VerbatimString { .. } => J::String(vtext(other).unwrap_or_default()), _ => J::String(format!("{other:?}")) },
    }
}
fn vint(v: &Value) -> Option<i64> { match v { Value::Int(i) => Some(*i), _ => vtext(v)?.trim().parse().ok() } }
/// The elements of an array reply (empty for anything else).
fn items(v: &Value) -> &[Value] { match v { Value::Array(a) | Value::Set(a) => a, Value::Push { data, .. } => data, _ => &[] } }
/// A server error inside a pipeline's reply, as an Err.
fn ok(v: Value) -> Result<Value, String> { match v { Value::ServerError(e) => Err(e.to_string()), v => Ok(v) } }

/// Special characters of a MATCH pattern escaped (a key prefix as a pattern).
fn glob_escape(s: &str) -> String { let mut o = String::new(); for c in s.chars() { if matches!(c, '*' | '?' | '[' | ']' | '\\') { o.push('\\'); } o.push(c); } o }
/// The MATCH pattern of a page: the filter box's (a word without * ? [ means "contains"), else the group's.
fn pattern(table: &str, filter: &str) -> String {
    let f = filter.trim();
    if f.is_empty() { return if table.trim().is_empty() { "*".into() } else { table.to_string() } }
    if f.contains(['*', '?', '[']) { f.to_string() } else { format!("*{}*", glob_escape(f)) }
}
/// (database index, keys, keys with an expiry) from INFO keyspace.
fn keyspace(info: &str) -> Vec<(i64, u64, u64)> {
    info.lines().filter_map(|l| {
        let (db, rest) = l.trim().split_once(':')?;
        let i = db.strip_prefix("db")?.parse().ok()?;
        let f = |k: &str| rest.split(',').find_map(|p| p.strip_prefix(k)?.strip_prefix('=')?.parse().ok()).unwrap_or(0);
        Some((i, f("keys"), f("expires")))
    }).collect()
}
fn info_field<'a>(info: &'a str, k: &str) -> Option<&'a str> { info.lines().find_map(|l| l.trim().strip_prefix(k)?.strip_prefix(':')) }

/// JSON elements kept until a record's JSON is DOC_CAP long; a "…(cut)" element when they stop early or `cut`.
fn capped(items: Vec<J>, cut: bool) -> Vec<J> {
    let mut out = vec![]; let mut size = 0; let mut stopped = cut;
    for i in items { size += i.to_string().len() + 1; if size > DOC_CAP { stopped = true; break } out.push(i); }
    if stopped { out.push(J::String(CUT.into())); }
    out
}
fn capped_map(m: Vec<(String, J)>, cut: bool, total: Option<i64>) -> Map<String, J> {
    let mut out = Map::new(); let mut size = 0; let mut stopped = cut;
    for (k, v) in m { size += k.len() + v.to_string().len() + 4; if size > DOC_CAP { stopped = true; break } out.insert(k, v); }
    if stopped { out.insert(CUT.into(), J::String(total.map(|t| format!("{t} fields in all")).unwrap_or_default())); }
    out
}
fn chars(s: &str, n: usize) -> String { if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n).collect::<String>()) } }

/// The value column and the record's JSON of one key, from its type, size and what was read of it.
fn shape(ty: &str, size: Option<i64>, content: &Value) -> (Option<String>, String) {
    let text = |v: &Value| vtext(v).unwrap_or_default();
    let pretty = |j: &J| serde_json::to_string_pretty(j).unwrap_or_default();
    match ty {
        "string" => {
            let s = text(content);
            let cut = size.is_some_and(|n| n as usize > s.len());
            (Some(chars(&s, 300)), J::String(if cut { format!("{s}{CUT}") } else { s }).to_string())
        }
        "hash" => {
            // HSCAN: [cursor, [field, value, …]]
            let a = items(content);
            let flat = a.get(1).map(items).unwrap_or(&[]);
            let more = a.first().and_then(vtext).is_some_and(|c| c != "0");
            let pairs: Vec<(String, J)> = flat.chunks(2).map(|p| (text(&p[0]), J::String(p.get(1).map(text).unwrap_or_default()))).collect();
            let preview: Map<String, J> = pairs.iter().take(PREVIEW).cloned().collect();
            (Some(J::Object(preview).to_string()), pretty(&J::Object(capped_map(pairs, more, size))))
        }
        "list" | "set" => {
            // LRANGE: [v, …]; SSCAN: [cursor, [v, …]]
            let (vals, more) = if ty == "set" { let a = items(content); (a.get(1).map(items).unwrap_or(&[]), a.first().and_then(vtext).is_some_and(|c| c != "0")) } else { (items(content), false) };
            let all: Vec<J> = vals.iter().map(|v| J::String(text(v))).collect();
            let more = more || size.is_some_and(|n| n as usize > all.len());
            (Some(J::Array(all.iter().take(PREVIEW).cloned().collect()).to_string()), pretty(&J::Array(capped(all, more))))
        }
        "zset" => {
            // ZRANGE … WITHSCORES: [member, score, …] (RESP3: [[member, score], …])
            let a = items(content);
            let all: Vec<J> = if a.first().is_some_and(|x| matches!(x, Value::Array(_))) { a.iter().map(|p| { let p = items(p); json!([p.first().map(text).unwrap_or_default(), p.get(1).map(score).unwrap_or(J::Null)]) }).collect() }
                else { a.chunks(2).map(|p| json!([text(&p[0]), p.get(1).map(score).unwrap_or(J::Null)])).collect() };
            let more = size.is_some_and(|n| n as usize > all.len());
            (Some(J::Array(all.iter().take(PREVIEW).cloned().collect()).to_string()), pretty(&J::Array(capped(all, more))))
        }
        "stream" => {
            // XREVRANGE: [[id, [field, value, …]], …], newest first
            let all: Vec<J> = items(content).iter().map(|e| { let e = items(e); let mut m = Map::new(); m.insert("id".into(), J::String(e.first().map(text).unwrap_or_default()));
                for p in e.get(1).map(items).unwrap_or(&[]).chunks(2) { m.insert(text(&p[0]), J::String(p.get(1).map(text).unwrap_or_default())); } J::Object(m) }).collect();
            let more = size.is_some_and(|n| n as usize > all.len());
            (Some(J::Array(all.iter().take(10).cloned().collect()).to_string()), pretty(&J::Array(capped(all, more))))
        }
        "ReJSON-RL" => {
            let s = text(content);
            let j: J = serde_json::from_str(&s).unwrap_or(J::String(s.clone()));
            // JSON.GET with a $ path answers an array of one
            let j = match j { J::Array(mut a) if a.len() == 1 => a.remove(0), j => j };
            let doc = pretty(&j);
            (Some(chars(&j.to_string(), 300)), if doc.len() > DOC_CAP { J::String(format!("{}{CUT}", chars(&j.to_string(), DOC_CAP))).to_string() } else { doc })
        }
        _ => (None, "null".into()),
    }
}
fn score(v: &Value) -> J { match v { Value::Double(d) => json!(d), v => vtext(v).and_then(|s| s.parse::<f64>().ok()).map(|f| json!(f)).unwrap_or(J::Null) } }

/// A command line in redis-cli's syntax: words, "…" with escapes (\n \t \xHH…), '…' (only \' escaped); an unquoted
/// line break starts another command.
pub fn split_args(text: &str) -> Result<Vec<Vec<String>>, String> {
    let c: Vec<char> = text.chars().collect();
    let (mut cmds, mut cur, mut i) = (vec![], vec![], 0);
    while i < c.len() {
        let ch = c[i];
        if ch == '\n' || ch == '\r' { if !cur.is_empty() { cmds.push(std::mem::take(&mut cur)); } i += 1; continue }
        if ch.is_whitespace() { i += 1; continue }
        let mut w = String::new();
        let mut quoted = false;
        while i < c.len() && !c[i].is_whitespace() {
            match c[i] {
                q @ ('"' | '\'') => {
                    quoted = true; i += 1;
                    loop {
                        let Some(&x) = c.get(i) else { return Err("A quote is not closed".into()) };
                        i += 1;
                        if x == q { break }
                        if x == '\\' && i < c.len() {
                            let n = c[i]; i += 1;
                            if q == '\'' { if n == '\'' { w.push('\''); } else { w.push('\\'); w.push(n); } continue }
                            match n {
                                'n' => w.push('\n'), 'r' => w.push('\r'), 't' => w.push('\t'), 'b' => w.push('\u{8}'), 'a' => w.push('\u{7}'),
                                'x' if i + 1 < c.len() && c[i].is_ascii_hexdigit() && c[i + 1].is_ascii_hexdigit() => { let h: String = c[i..i + 2].iter().collect(); w.push(u8::from_str_radix(&h, 16).unwrap_or(b'?') as char); i += 2; }
                                o => w.push(o),
                            }
                        } else { w.push(x); }
                    }
                    if i < c.len() && !c[i].is_whitespace() { return Err("A closing quote must be followed by a space".into()) }
                }
                x => { w.push(x); i += 1; }
            }
        }
        if quoted || !w.is_empty() { cur.push(w); }
    }
    if !cur.is_empty() { cmds.push(cur); }
    Ok(cmds)
}
/// The single command of a console's text.
fn one_command(text: &str) -> Result<Vec<String>, String> {
    let mut c = split_args(text)?;
    match c.len() { 0 => Err("Nothing to run".into()), 1 => Ok(c.remove(0)), _ => Err("One command at a time".into()) }
}

/// Commands named with two words (CONFIG SET, MEMORY USAGE…).
const TWO_WORDS: &[&str] = &["CONFIG", "MEMORY", "OBJECT", "CLIENT", "SCRIPT", "FUNCTION", "XINFO", "XGROUP", "CLUSTER", "COMMAND", "ACL", "MODULE", "LATENCY", "SLOWLOG"];
const READS: &[&str] = &["GET", "MGET", "GETRANGE", "SUBSTR", "STRLEN", "EXISTS", "TYPE", "TTL", "PTTL", "EXPIRETIME", "PEXPIRETIME", "KEYS", "SCAN", "HGET", "HMGET", "HGETALL", "HKEYS", "HVALS", "HLEN",
    "HEXISTS", "HSCAN", "HSTRLEN", "HRANDFIELD", "LRANGE", "LINDEX", "LLEN", "LPOS", "SMEMBERS", "SISMEMBER", "SMISMEMBER", "SCARD", "SSCAN", "SRANDMEMBER", "SINTER", "SUNION", "SDIFF",
    "ZRANGE", "ZRANGEBYSCORE", "ZRANGEBYLEX", "ZREVRANGE", "ZREVRANGEBYSCORE", "ZSCORE", "ZMSCORE", "ZCARD", "ZCOUNT", "ZLEXCOUNT", "ZRANK", "ZREVRANK", "ZSCAN", "ZRANDMEMBER",
    "XRANGE", "XREVRANGE", "XLEN", "XINFO", "INFO", "DBSIZE", "PING", "ECHO", "TIME", "MEMORY USAGE", "OBJECT ENCODING", "OBJECT FREQ", "OBJECT IDLETIME", "OBJECT REFCOUNT",
    "GETBIT", "BITCOUNT", "BITPOS", "PFCOUNT", "GEOPOS", "GEODIST", "GEOHASH", "GEOSEARCH", "GEORADIUS_RO", "GEORADIUSBYMEMBER_RO",
    "JSON.GET", "JSON.MGET", "JSON.TYPE", "JSON.OBJKEYS", "JSON.OBJLEN", "JSON.ARRLEN", "JSON.STRLEN", "FT.SEARCH", "FT.AGGREGATE", "FT.INFO", "FT._LIST",
    "TS.GET", "TS.MGET", "TS.RANGE", "TS.REVRANGE", "TS.MRANGE", "TS.INFO", "RANDOMKEY", "LASTSAVE", "COMMAND"];
const SCHEMAS: &[&str] = &["FLUSHDB", "FLUSHALL", "SWAPDB", "CONFIG SET", "CONFIG REWRITE", "CONFIG RESETSTAT", "FUNCTION FLUSH", "SCRIPT FLUSH", "MODULE"];

fn verb_of(args: &[String]) -> String {
    let first = args.first().map(|s| s.to_uppercase()).unwrap_or_default();
    match args.get(1) { Some(s) if TWO_WORDS.contains(&first.as_str()) => format!("{first} {}", s.to_uppercase()), _ => first }
}
fn kind_of(verb: &str) -> Kind {
    let first = verb.split(' ').next().unwrap_or("");
    if READS.contains(&verb) || (first != "MEMORY" && first != "OBJECT" && READS.contains(&first) && TWO_WORDS.contains(&first)) { return Kind::Read }
    if SCHEMAS.contains(&verb) || SCHEMAS.contains(&first) { return Kind::Schema }
    if verb == "SELECT" { return Kind::Other }
    Kind::Write
}
/// What a Redis command does: Read, Write (every command not known to only read: asked first) or Schema (FLUSHDB,
/// CONFIG SET…). `verb` is the command in capitals (two words for CONFIG SET, MEMORY USAGE…).
pub fn classify(text: &str) -> Statement {
    let t = text.trim().to_string();
    let Ok(cmds) = split_args(text) else { return Statement { text: t, kind: Kind::Write, verb: String::new(), no_where: false } };
    let rank = |k: Kind| match k { Kind::Read => 0, Kind::Other | Kind::Tx => 1, Kind::Write => 2, Kind::Schema => 3 };
    // several commands: the one that does the most decides
    let worst = cmds.iter().map(|c| { let v = verb_of(c); (kind_of(&v), v) }).max_by_key(|(k, _)| rank(*k));
    let Some((kind, verb)) = worst else { return Statement { text: t, kind: Kind::Other, verb: String::new(), no_where: false } };
    let no_where = cmds.iter().any(|c| matches!(verb_of(c).as_str(), "FLUSHDB" | "FLUSHALL"));
    Statement { text: t, kind, verb, no_where }
}
/// Commands the console does not run, and why.
fn refused(verb: &str) -> Option<String> {
    let first = verb.split(' ').next().unwrap_or("");
    Some(match first {
        "MONITOR" | "SUBSCRIBE" | "PSUBSCRIBE" | "SSUBSCRIBE" | "SYNC" | "PSYNC" => format!("{first} never ends (it streams until stopped): run it from redis-cli in a terminal."),
        "SHUTDOWN" => "Run SHUTDOWN from redis-cli if you mean it.".into(),
        "DEBUG" => "DEBUG can stop or crash the server: run it from redis-cli if you mean it.".into(),
        "MULTI" | "EXEC" | "DISCARD" | "WATCH" | "UNWATCH" => "Transactions (MULTI … EXEC) need a connection of their own: run them from redis-cli, or as one script with EVAL.".into(),
        "QUIT" | "RESET" | "HELLO" => format!("{first} would change the connection Tern shares with the key browser: run it from redis-cli."),
        _ if verb == "CLIENT REPLY" => "CLIENT REPLY would change the connection Tern shares with the key browser: run it from redis-cli.".into(),
        _ => return None,
    })
}

/// A command's reply as rows: nil, a number or a text as one row; an array as (#, value); a map, HGETALL's or CONFIG
/// GET's pairs and WITHSCORES as (field, value).
fn reply_rows(args: &[String], v: Value, limit: usize) -> Result<Rows, String> {
    let verb = verb_of(args);
    let has = |w: &str| args.iter().skip(1).any(|a| a.eq_ignore_ascii_case(w));
    let scores = has("WITHSCORES");
    let pairs_cmd = verb == "HGETALL" || verb == "CONFIG GET" || scores || (verb == "HRANDFIELD" && has("WITHVALUES"));
    let col = |n: &str, ty: &str| Col { name: n.into(), ty: ty.into() };
    let cell = |v: &Value| match v { Value::Nil => None, Value::Array(_) | Value::Set(_) | Value::Map(_) | Value::Push { .. } => Some(vjson(v).to_string()), v => vtext(v) };
    let mut r = Rows::default();
    match v {
        Value::ServerError(e) => return Err(e.to_string()),
        Value::Attribute { data, .. } => return reply_rows(args, *data, limit),
        Value::Nil => { r.cols = vec![col("reply", "string")]; r.rows = vec![vec![Some("(nil)".into())]]; }
        Value::Map(m) => { r.cols = vec![col("field", "string"), col("value", "string")]; r.rows = m.iter().map(|(k, v)| vec![vtext(k), cell(v)]).collect(); }
        Value::Array(a) | Value::Set(a) if pairs_cmd && a.len() % 2 == 0 && a.iter().all(|x| !matches!(x, Value::Array(_))) => {
            r.cols = if scores { vec![col("member", "string"), col("score", "double")] } else { vec![col("field", "string"), col("value", "string")] };
            r.rows = a.chunks(2).map(|p| vec![cell(&p[0]), cell(&p[1])]).collect();
        }
        Value::Array(a) | Value::Set(a) if pairs_cmd && a.iter().all(|x| matches!(x, Value::Array(p) if p.len() == 2)) => {
            r.cols = if scores { vec![col("member", "string"), col("score", "double")] } else { vec![col("field", "string"), col("value", "string")] };
            r.rows = a.iter().map(|p| { let p = items(p); vec![cell(&p[0]), cell(&p[1])] }).collect();
        }
        Value::Array(a) | Value::Set(a) => { r.cols = vec![col("#", "int"), col("value", "string")]; r.rows = a.iter().enumerate().map(|(i, x)| vec![Some((i + 1).to_string()), cell(x)]).collect(); }
        v => {
            let ty = match v { Value::Int(_) => "int", Value::Double(_) => "double", _ => "string" };
            if let (Value::Int(n), Kind::Write) = (&v, kind_of(&verb)) { r.affected = (*n).max(0) as u64; }
            r.cols = vec![col("reply", ty)]; r.rows = vec![vec![cell(&v)]];
        }
    }
    if r.rows.len() > limit { r.rows.truncate(limit); r.more = true; }
    Ok(r)
}

/// A JSON value as the text Redis stores (a JSON string as is, anything else as compact JSON).
fn json_text(v: &J) -> String { match v { J::String(s) => s.clone(), J::Null => String::new(), v => v.to_string() } }

impl Kv {
    pub async fn connect(cfg: &DbConn, host: &str, port: u16, pass: &str) -> Result<Kv, String> {
        let info = conn_info(cfg, host, port, pass)?;
        let cur = info.redis_settings().db();
        let mut k = Kv { info, conns: HashMap::new(), cur };
        k.call(cur, &redis::cmd("PING")).await?;
        Ok(k)
    }
    /// The connection of a database index (opened, with its own SELECT, when first used).
    async fn conn(&mut self, i: i64) -> Result<MultiplexedConnection, String> {
        if let Some(c) = self.conns.get(&i) { return Ok(c.clone()) }
        let info = self.info.clone().set_redis_settings(self.info.redis_settings().clone().set_db(i));
        let client = redis::Client::open(info).map_err(|e| friendly(&e))?;
        let cfg = redis::AsyncConnectionConfig::new().set_connection_timeout(Some(LIMIT)).set_response_timeout(Some(LIMIT));
        let c = tokio::time::timeout(LIMIT + Duration::from_secs(1), client.get_multiplexed_async_connection_with_config(&cfg)).await
            .map_err(|_| format!("No answer within {} s (the server is busy, or the address is wrong).", LIMIT.as_secs()))?.map_err(|e| friendly(&e))?;
        self.conns.insert(i, c.clone());
        Ok(c)
    }
    /// A connection that broke is opened again on the next call.
    fn broke(&mut self, i: i64, e: &RedisError) { if e.is_io_error() || e.is_connection_dropped() || e.is_unrecoverable_error() || e.is_timeout() { self.conns.remove(&i); } }
    async fn call(&mut self, i: i64, c: &redis::Cmd) -> Result<Value, String> {
        let mut con = self.conn(i).await?;
        match c.query_async::<Value>(&mut con).await { Ok(v) => Ok(v), Err(e) => { self.broke(i, &e); Err(friendly(&e)) } }
    }
    /// A pipeline's replies, one per command (a command's error as Value::ServerError).
    async fn pipe(&mut self, i: i64, p: &mut redis::Pipeline) -> Result<Vec<Value>, String> {
        if p.is_empty() { return Ok(vec![]) }
        let mut con = self.conn(i).await?;
        match p.ignore_errors().query_async::<Vec<Value>>(&mut con).await { Ok(v) => Ok(v), Err(e) => { self.broke(i, &e); Err(friendly(&e)) } }
    }
    async fn int(&mut self, i: i64, c: &redis::Cmd) -> Result<i64, String> { let v = self.call(i, c).await?; vint(&v).ok_or_else(|| format!("Unexpected answer: {}", vtext(&v).unwrap_or_default())) }
    /// One SCAN step: (next cursor, keys).
    async fn scan(&mut self, i: i64, cursor: &str, pat: &str) -> Result<(String, Vec<String>), String> {
        let mut c = redis::cmd("SCAN"); c.arg(cursor);
        if pat != "*" { c.arg("MATCH").arg(pat); }
        c.arg("COUNT").arg(SCAN_COUNT);
        let v = self.call(i, &c).await?;
        let a = items(&v);
        let next = a.first().and_then(vtext).unwrap_or_else(|| "0".into());
        Ok((next, a.get(1).map(items).unwrap_or(&[]).iter().filter_map(vtext).collect()))
    }
    /// Keys matching `pat`, until `want` are found or `cap` keys were looked at: (keys, the scan did not finish).
    async fn collect(&mut self, i: i64, pat: &str, want: usize, cap: usize) -> Result<(Vec<String>, bool), String> {
        let (mut keys, mut seen, mut looked, mut cursor) = (vec![], HashSet::new(), 0, "0".to_string());
        loop {
            let (next, ks) = self.scan(i, &cursor, pat).await?;
            looked += SCAN_COUNT;
            for k in ks { if seen.insert(k.clone()) { keys.push(k); } }
            cursor = next;
            if cursor == "0" { return Ok((keys, false)) }
            if keys.len() >= want || looked >= cap { return Ok((keys, true)) }
        }
    }

    /// "db0".."dbN": the databases that hold keys (INFO keyspace), with db0 and the connection's own.
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        let v = self.call(self.cur, redis::cmd("INFO").arg("keyspace")).await?;
        let mut n: Vec<i64> = keyspace(&vtext(&v).unwrap_or_default()).into_iter().map(|(i, _, _)| i).collect();
        n.push(0); n.push(self.info.redis_settings().db());
        n.sort(); n.dedup();
        Ok(n.into_iter().map(|i| format!("db{i}")).collect())
    }
    /// Key groups, as RedisInsight's namespaces: "*" (every key) first, then one per prefix before the first ':' (from
    /// up to 20,000 keys: "sampled" when there were more).
    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> {
        let i = db_index(db)?;
        let total = self.int(i, &redis::cmd("DBSIZE")).await?.max(0) as u64;
        let (mut groups, mut seen, mut cursor, mut early) = (BTreeMap::<String, u64>::new(), 0usize, "0".to_string(), false);
        loop {
            let (next, ks) = self.scan(i, &cursor, "*").await?;
            seen += ks.len();
            for k in ks { if let Some((p, _)) = k.split_once(':') { *groups.entry(p.to_string()).or_default() += 1; } }
            cursor = next;
            if cursor == "0" { break }
            if seen >= GROUP_SCAN { early = true; break }
        }
        let mut out = vec![TableInfo { name: "*".into(), kind: "keys".into(), rows: Some(total), comment: String::new() }];
        out.extend(groups.into_iter().map(|(p, n)| TableInfo { name: format!("{}:*", glob_escape(&p)), kind: "keys".into(), rows: Some(n), comment: if early { "sampled".into() } else { String::new() } }));
        Ok(out)
    }
    pub async fn describe(&mut self, db: &str, table: &str) -> Result<Describe, String> {
        let i = db_index(db)?;
        let c = |n: &str, ty: &str, key: &str, comment: &str| Column { name: n.into(), ty: ty.into(), nullable: key.is_empty(), key: key.into(), default: None, extra: String::new(), comment: comment.into() };
        let columns = vec![c("key", "string", "PRI", "the key's name"), c("type", "string", "", "string, hash, list, set, zset, stream…"), c("ttl", "int", "", "seconds left; -1: no expiry"),
            c("size", "int", "", "length, or number of elements"), c("value", "json", "", "")];
        let mut p = redis::pipe();
        p.cmd("INFO").arg("server").cmd("INFO").arg("memory").cmd("INFO").arg("keyspace");
        let v = self.pipe(i, &mut p).await?;
        let t: Vec<String> = v.iter().map(|x| vtext(x).unwrap_or_default()).collect();
        let (server, memory, ks) = (t.first().cloned().unwrap_or_default(), t.get(1).cloned().unwrap_or_default(), t.get(2).cloned().unwrap_or_default());
        let mut ddl = vec![];
        match (info_field(&server, "valkey_version"), info_field(&server, "redis_version")) {
            (Some(v), _) => ddl.push(format!("Valkey {v}")), (None, Some(v)) => ddl.push(format!("Redis {v}")), _ => {}
        }
        if let Some(m) = info_field(&server, "redis_mode").or(info_field(&server, "server_mode")) { ddl.push(format!("Mode: {m}")); }
        if let Some(m) = info_field(&memory, "used_memory_human") { ddl.push(format!("Used memory: {m}{}", info_field(&memory, "maxmemory_human").filter(|x| *x != "0B").map(|x| format!(" of {x}")).unwrap_or_default())); }
        let keys: Vec<String> = keyspace(&ks).into_iter().map(|(d, n, e)| format!("db{d}: {n} keys ({e} with expiry)")).collect();
        if !keys.is_empty() { ddl.push(format!("Keys:\n  {}", keys.join("\n  "))); }
        ddl.push(format!("Pattern: {}", if table.is_empty() { "*" } else { table }));
        Ok(Describe { columns, indexes: vec![], fks: vec![], ddl: ddl.join("\n") })
    }
    pub async fn routines(&mut self, _db: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![]) }

    /// One command in redis-cli's syntax, in the console's database; SELECT n changes that database.
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let t0 = Instant::now();
        let args = one_command(sql)?;
        let verb = verb_of(&args);
        if let Some(why) = refused(&verb) { return Err(why) }
        if verb == "SELECT" {
            let i = db_index(args.get(1).map(String::as_str).ok_or("SELECT needs a database number")?)?;
            self.conn(i).await?;
            self.cur = i;
            return Ok(Rows { cols: vec![Col { name: "reply".into(), ty: "string".into() }], rows: vec![vec![Some("OK".into())]], ms: t0.elapsed().as_millis() as u64, note: format!("db{i}"), ..Default::default() })
        }
        let mut c = redis::cmd(&args[0]);
        for a in &args[1..] { c.arg(a); }
        let cur = self.cur;
        let v = if timeout_s > 0 { tokio::time::timeout(Duration::from_secs(timeout_s as u64), self.call(cur, &c)).await.map_err(|_| { self.conns.remove(&cur); "Stopped: it ran longer than the time limit.".to_string() })?? }
            else { self.call(cur, &c).await? };
        let mut r = reply_rows(&args, v, limit)?;
        r.ms = t0.elapsed().as_millis() as u64;
        Ok(r)
    }
    /// Claude's reads: only commands known to read (GET, HGETALL, SCAN, INFO…), one at a time, capped.
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        one_command(sql)?;
        let st = classify(sql);
        if st.kind != Kind::Read { return Err(format!("Not a read ({}): it needs permission to change data", st.verb)) }
        self.run(sql, limit, if timeout_s == 0 { LIMIT.as_secs() as u32 } else { timeout_s }).await
    }
    /// A page of keys: those matching the group's pattern (or the filter box's), each with its type, TTL, size and value.
    pub async fn page(&mut self, db: &str, table: &str, filter: &str, _order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        let t0 = Instant::now();
        let i = db_index(db)?;
        let pat = pattern(table, filter);
        let (keys, unfinished) = self.collect(i, &pat, offset as usize + limit + 1, PAGE_SCAN).await?;
        let more = keys.len() > offset as usize + limit || (unfinished && keys.len() >= offset as usize + limit);
        let keys: Vec<String> = keys.into_iter().skip(offset as usize).take(limit).collect();
        let short = unfinished && !more;
        let mut r = self.records(i, &keys).await?;
        r.more = more;
        if short { r.note = format!("Stopped after looking at {PAGE_SCAN} keys: a narrower pattern finds the rest"); }
        r.ms = t0.elapsed().as_millis() as u64;
        Ok(r)
    }
    /// The grid's rows of these keys: TYPE and TTL in one round trip, size and content in a second.
    async fn records(&mut self, i: i64, keys: &[String]) -> Result<Rows, String> {
        let col = |n: &str, ty: &str| Col { name: n.into(), ty: ty.into() };
        let mut r = Rows { cols: vec![col("key", "string"), col("type", "string"), col("ttl", "int"), col("size", "int"), col("value", "json")], key_col: Some(0), ..Default::default() };
        if keys.is_empty() { return Ok(r) }
        let mut p = redis::pipe();
        for k in keys { p.cmd("TYPE").arg(k).cmd("TTL").arg(k); }
        let a = self.pipe(i, &mut p).await?;
        let types: Vec<String> = (0..keys.len()).map(|n| a.get(n * 2).and_then(vtext).unwrap_or_default()).collect();
        let ttls: Vec<Option<String>> = (0..keys.len()).map(|n| a.get(n * 2 + 1).and_then(vtext)).collect();
        // per key: its size and its content (two replies each, a PING where there is nothing to ask)
        let mut p = redis::pipe();
        let n_elems = ELEMS as i64;
        for (k, ty) in keys.iter().zip(&types) {
            match ty.as_str() {
                "string" => { p.cmd("STRLEN").arg(k).cmd("GETRANGE").arg(k).arg(0).arg(DOC_CAP as i64 - 1); }
                "hash" => { p.cmd("HLEN").arg(k).cmd("HSCAN").arg(k).arg(0).arg("COUNT").arg(ELEMS); }
                "list" => { p.cmd("LLEN").arg(k).cmd("LRANGE").arg(k).arg(0).arg(n_elems - 1); }
                "set" => { p.cmd("SCARD").arg(k).cmd("SSCAN").arg(k).arg(0).arg("COUNT").arg(ELEMS); }
                "zset" => { p.cmd("ZCARD").arg(k).cmd("ZRANGE").arg(k).arg(0).arg(n_elems - 1).arg("WITHSCORES"); }
                "stream" => { p.cmd("XLEN").arg(k).cmd("XREVRANGE").arg(k).arg("+").arg("-").arg("COUNT").arg(100); }
                "ReJSON-RL" => { p.cmd("JSON.STRLEN").arg(k).cmd("JSON.GET").arg(k); }
                _ => { p.cmd("PING").cmd("PING"); }
            }
        }
        let b = self.pipe(i, &mut p).await?;
        for (n, k) in keys.iter().enumerate() {
            let ty = &types[n];
            let size = b.get(n * 2).filter(|_| ty != "ReJSON-RL").and_then(vint);
            let (preview, doc) = shape(ty, size, b.get(n * 2 + 1).unwrap_or(&Value::Nil));
            r.rows.push(vec![Some(k.clone()), Some(ty.clone()), ttls[n].clone(), size.map(|s| s.to_string()), preview]);
            r.docs.push(doc);
        }
        Ok(r)
    }
    /// Keys of a group (or the filter box's pattern): DBSIZE for every key, else counted with SCAN (at most 200,000 looked at).
    pub async fn count(&mut self, db: &str, table: &str, filter: &str) -> Result<u64, String> {
        let i = db_index(db)?;
        let pat = pattern(table, filter);
        if pat == "*" { return Ok(self.int(i, &redis::cmd("DBSIZE")).await?.max(0) as u64) }
        Ok(self.collect(i, &pat, usize::MAX, PAGE_SCAN).await?.0.len() as u64)
    }
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> {
        let args = one_command(sql).ok()?;
        match verb_of(&args).as_str() { "DEL" | "UNLINK" => Some(args.len() as u64 - 1), "FLUSHDB" => { let cur = self.cur; self.int(cur, &redis::cmd("DBSIZE")).await.ok().map(|n| n.max(0) as u64) } _ => None }
    }
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> { self.run(sql, 1, 0).await.map(|_| ()) }
    pub async fn explain(&mut self, _sql: &str) -> Result<String, String> { Err("Redis has no query plans: a command does exactly what it says.".into()) }

    /// A key changed from the grid or by Claude. "save" with a key: values "value" (by its type), "ttl" (seconds; -1 or
    /// null: no expiry), "key" (a new name); without a key: a new key from "key", "type", "value", "ttl". "delete".
    pub async fn change(&mut self, db: &str, _table: &str, c: &Change) -> Result<u64, String> {
        let i = db_index(db)?;
        let v = &c.values;
        match (c.op.as_str(), c.key.as_deref()) {
            ("delete", Some(k)) => {
                let n = match self.int(i, redis::cmd("UNLINK").arg(k)).await { Ok(n) => n, Err(e) if e.to_lowercase().contains("unknown command") => self.int(i, redis::cmd("DEL").arg(k)).await?, Err(e) => return Err(e) };
                Ok(n.max(0) as u64)
            }
            ("delete", None) => Err("Which key? (none given)".into()),
            ("save", None) => {
                let k = v.get("key").and_then(J::as_str).filter(|k| !k.is_empty()).ok_or("A new key needs a name")?;
                let ty = v.get("type").and_then(J::as_str).unwrap_or("string");
                if self.int(i, redis::cmd("EXISTS").arg(k)).await? > 0 { return Err(format!("A key named {k} already exists")) }
                self.set_value(i, k, ty, v.get("value").unwrap_or(&J::Null), true).await?;
                if let Some(t) = v.get("ttl") { self.set_ttl(i, k, t).await?; }
                Ok(1)
            }
            ("save" | "ttl", Some(k)) => {
                let mut k = k.to_string();
                if let Some(new) = v.get("key").and_then(J::as_str).filter(|n| *n != k && !n.is_empty()) {
                    if self.int(i, redis::cmd("RENAMENX").arg(&k).arg(new)).await? == 0 { return Err(format!("A key named {new} already exists")) }
                    k = new.to_string();
                }
                if let Some(val) = v.get("value") {
                    let ty = vtext(&self.call(i, redis::cmd("TYPE").arg(&k)).await?).unwrap_or_default();
                    self.set_value(i, &k, &ty, val, false).await?;
                }
                if let Some(t) = v.get("ttl") { self.set_ttl(i, &k, t).await?; }
                Ok(1)
            }
            (op, _) => Err(format!("Not a change Redis keys take: {op}")),
        }
    }
    /// A key's value set by its type: a string (its expiry kept), a hash's fields (null: removed), a list, set or
    /// sorted set replaced at once (MULTI, its expiry kept), a JSON document.
    async fn set_value(&mut self, i: i64, k: &str, ty: &str, val: &J, new: bool) -> Result<(), String> {
        let check = |v: Vec<Value>| -> Result<(), String> { for x in v { ok(x)?; } Ok(()) };
        match ty {
            "string" => {
                let mut c = redis::cmd("SET"); c.arg(k).arg(json_text(val));
                if new { c.arg("NX"); } else { c.arg("KEEPTTL"); }
                match self.call(i, &c).await {
                    Ok(_) => Ok(()),
                    // before Redis 6 there is no KEEPTTL: the expiry is read and set again
                    Err(e) if !new && e.to_lowercase().contains("syntax") => {
                        let ttl = self.int(i, redis::cmd("PTTL").arg(k)).await?;
                        let mut p = redis::pipe(); p.atomic().cmd("SET").arg(k).arg(json_text(val));
                        if ttl > 0 { p.cmd("PEXPIRE").arg(k).arg(ttl); }
                        check(self.pipe(i, &mut p).await?)
                    }
                    Err(e) => Err(e),
                }
            }
            "hash" => {
                let J::Object(m) = val else { return Err("A hash's value is a JSON object of fields".into()) };
                let (gone, set): (Vec<_>, Vec<_>) = m.iter().partition(|(_, v)| v.is_null());
                if new && set.is_empty() { return Err("A hash needs at least one field".into()) }
                let mut p = redis::pipe(); p.atomic();
                if !gone.is_empty() { p.cmd("HDEL").arg(k); for (f, _) in &gone { p.arg(f.as_str()); } }
                if !set.is_empty() { p.cmd("HSET").arg(k); for (f, v) in &set { p.arg(f.as_str()).arg(json_text(v)); } }
                check(self.pipe(i, &mut p).await?)
            }
            "list" | "set" | "zset" => {
                let elems: Vec<(String, Option<f64>)> = match (ty, val) {
                    ("zset", J::Object(m)) => m.iter().map(|(f, s)| (f.clone(), s.as_f64())).collect(),
                    ("zset", J::Array(a)) => a.iter().map(|p| match p { J::Array(p) => (p.first().map(json_text).unwrap_or_default(), p.get(1).and_then(|s| s.as_f64().or_else(|| s.as_str()?.parse().ok()))), x => (json_text(x), None) }).collect(),
                    (_, J::Array(a)) => a.iter().map(|x| (json_text(x), Some(0.0))).collect(),
                    _ => return Err(format!("A {ty}'s value is a JSON array{}", if ty == "zset" { " of [member, score]" } else { "" })),
                };
                if let Some((m, _)) = elems.iter().find(|(_, s)| s.is_none()) { return Err(format!("No score for {m}")) }
                let ttl = if new { -1 } else { self.int(i, redis::cmd("PTTL").arg(k)).await? };
                let mut p = redis::pipe(); p.atomic().cmd("DEL").arg(k);
                if !elems.is_empty() {
                    p.cmd(match ty { "list" => "RPUSH", "set" => "SADD", _ => "ZADD" }).arg(k);
                    for (m, s) in &elems { if ty == "zset" { p.arg(s.unwrap_or(0.0)); } p.arg(m.as_str()); }
                    if ttl > 0 { p.cmd("PEXPIRE").arg(k).arg(ttl); }
                }
                check(self.pipe(i, &mut p).await?)
            }
            "ReJSON-RL" => { self.call(i, redis::cmd("JSON.SET").arg(k).arg("$").arg(val.to_string())).await.map(|_| ()) }
            "none" => Err(format!("The key {k} no longer exists")),
            t => Err(format!("A {t} is changed in the console (with its own commands)")),
        }
    }
    /// The expiry: seconds > 0 → EXPIRE; -1, 0 or null → PERSIST (no expiry).
    async fn set_ttl(&mut self, i: i64, k: &str, t: &J) -> Result<(), String> {
        let secs = t.as_i64().or_else(|| t.as_f64().map(|f| f.ceil() as i64)).or_else(|| t.as_str()?.trim().parse().ok());
        match secs { Some(n) if n > 0 => self.call(i, redis::cmd("EXPIRE").arg(k).arg(n)).await.map(|_| ()), _ => self.call(i, redis::cmd("PERSIST").arg(k)).await.map(|_| ()) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};

    #[derive(Clone, Debug)]
    enum FV { S(String), H(Vec<(String, String)>), L(Vec<String>) }
    #[derive(Default)]
    struct Fake { dbs: HashMap<i64, BTreeMap<String, (FV, i64)>>, log: Vec<String> }
    enum R { Ok, St(&'static str), Err(String), Int(i64), Bulk(Option<String>), Arr(Vec<R>) }
    fn enc(r: &R, o: &mut Vec<u8>) {
        match r {
            R::Ok => o.extend(b"+OK\r\n"), R::St(s) => o.extend(format!("+{s}\r\n").bytes()), R::Err(e) => o.extend(format!("-{e}\r\n").bytes()), R::Int(i) => o.extend(format!(":{i}\r\n").bytes()),
            R::Bulk(None) => o.extend(b"$-1\r\n"), R::Bulk(Some(s)) => { o.extend(format!("${}\r\n", s.len()).bytes()); o.extend(s.bytes()); o.extend(b"\r\n"); }
            R::Arr(a) => { o.extend(format!("*{}\r\n", a.len()).bytes()); for x in a { enc(x, o); } }
        }
    }
    fn glob(p: &str, s: &str) -> bool {
        let (p, s): (Vec<char>, Vec<char>) = (p.chars().collect(), s.chars().collect());
        fn m(p: &[char], s: &[char]) -> bool { match p.first() { None => s.is_empty(), Some('*') => (0..=s.len()).any(|i| m(&p[1..], &s[i..])), Some('?') => !s.is_empty() && m(&p[1..], &s[1..]), Some('\\') if p.len() > 1 => s.first() == Some(&p[1]) && m(&p[2..], &s[1..]), Some(c) => s.first() == Some(c) && m(&p[1..], &s[1..]) } }
        m(&p, &s)
    }
    fn bulk(s: &str) -> R { R::Bulk(Some(s.into())) }
    /// One command against the fake's data (SCAN looks at 2 keys per call, so pages need several).
    fn answer(f: &mut Fake, db: &mut i64, a: &[String]) -> R {
        f.log.push(a.join(" "));
        let up = a[0].to_uppercase();
        let arg = |n: usize| a.get(n).cloned().unwrap_or_default();
        if up == "AUTH" { return if a.last().map(String::as_str) == Some("secret") { R::Ok } else { R::Err("WRONGPASS invalid username-password pair or user is disabled.".into()) } }
        if up == "SELECT" { *db = arg(1).parse().unwrap_or(0); return R::Ok }
        if up == "PING" { return R::St("PONG") }
        if up == "CLIENT" { return R::Ok }
        let d = f.dbs.entry(*db).or_default();
        match up.as_str() {
            "INFO" => bulk("# Server\r\nredis_version:7.2.4\r\nredis_mode:standalone\r\n# Memory\r\nused_memory_human:1.00M\r\n# Keyspace\r\ndb0:keys=5,expires=1,avg_ttl=0\r\ndb3:keys=1,expires=0,avg_ttl=0\r\n"),
            "DBSIZE" => R::Int(d.len() as i64),
            "SCAN" => {
                let c: usize = arg(1).parse().unwrap_or(0);
                let pat = a.iter().position(|x| x.eq_ignore_ascii_case("MATCH")).map(|i| arg(i + 1)).unwrap_or("*".into());
                let keys: Vec<&String> = d.keys().collect();
                let next = if c + 2 >= keys.len() { 0 } else { c + 2 };
                R::Arr(vec![bulk(&next.to_string()), R::Arr(keys.iter().skip(c).take(2).filter(|k| glob(&pat, k)).map(|k| bulk(k)).collect())])
            }
            "TYPE" => R::St(match d.get(&arg(1)) { Some((FV::S(_), _)) => "string", Some((FV::H(_), _)) => "hash", Some((FV::L(_), _)) => "list", None => "none" }),
            "TTL" | "PTTL" => R::Int(d.get(&arg(1)).map(|x| x.1).unwrap_or(-2)),
            "STRLEN" => R::Int(match d.get(&arg(1)) { Some((FV::S(s), _)) => s.len() as i64, _ => 0 }),
            "HLEN" => R::Int(match d.get(&arg(1)) { Some((FV::H(h), _)) => h.len() as i64, _ => 0 }),
            "LLEN" => R::Int(match d.get(&arg(1)) { Some((FV::L(l), _)) => l.len() as i64, _ => 0 }),
            "GET" | "GETRANGE" => match d.get(&arg(1)) { Some((FV::S(s), _)) => bulk(s), None => R::Bulk(None), _ => R::Err("WRONGTYPE".into()) },
            "HSCAN" | "HGETALL" => { let h = match d.get(&arg(1)) { Some((FV::H(h), _)) => h.clone(), _ => vec![] }; let flat = R::Arr(h.iter().flat_map(|(k, v)| [bulk(k), bulk(v)]).collect()); if up == "HSCAN" { R::Arr(vec![bulk("0"), flat]) } else { flat } }
            "LRANGE" => R::Arr(match d.get(&arg(1)) { Some((FV::L(l), _)) => l.iter().map(|x| bulk(x)).collect(), _ => vec![] }),
            "SET" => {
                let nx = a.iter().any(|x| x.eq_ignore_ascii_case("NX")); let keep = a.iter().any(|x| x.eq_ignore_ascii_case("KEEPTTL"));
                if nx && d.contains_key(&arg(1)) { return R::Bulk(None) }
                let ttl = if keep { d.get(&arg(1)).map(|x| x.1).unwrap_or(-1) } else { -1 };
                d.insert(arg(1), (FV::S(arg(2)), ttl)); R::Ok
            }
            "HSET" => { let e = d.entry(arg(1)).or_insert((FV::H(vec![]), -1)); let FV::H(h) = &mut e.0 else { return R::Err("WRONGTYPE".into()) }; let mut n = 0;
                for p in a[2..].chunks(2) { match h.iter_mut().find(|(k, _)| *k == p[0]) { Some(x) => x.1 = p[1].clone(), None => { h.push((p[0].clone(), p[1].clone())); n += 1; } } } R::Int(n) }
            "HDEL" => { let Some((FV::H(h), _)) = d.get_mut(&arg(1)) else { return R::Int(0) }; let b = h.len(); h.retain(|(k, _)| !a[2..].contains(k)); R::Int((b - h.len()) as i64) }
            "RPUSH" => { let e = d.entry(arg(1)).or_insert((FV::L(vec![]), -1)); let FV::L(l) = &mut e.0 else { return R::Err("WRONGTYPE".into()) }; l.extend(a[2..].iter().cloned()); R::Int(l.len() as i64) }
            "DEL" | "UNLINK" => R::Int(a[1..].iter().filter(|k| d.remove(*k).is_some()).count() as i64),
            "EXISTS" => R::Int(a[1..].iter().filter(|k| d.contains_key(*k)).count() as i64),
            "EXPIRE" | "PEXPIRE" => match d.get_mut(&arg(1)) { Some(x) => { x.1 = arg(2).parse().unwrap_or(-1); R::Int(1) } None => R::Int(0) },
            "PERSIST" => match d.get_mut(&arg(1)) { Some(x) => { x.1 = -1; R::Int(1) } None => R::Int(0) },
            "RENAMENX" => { if d.contains_key(&arg(2)) { return R::Int(0) } match d.remove(&arg(1)) { Some(x) => { d.insert(arg(2), x); R::Int(1) } None => R::Err("ERR no such key".into()) } }
            "ECHO" => bulk(&arg(1)),
            _ => R::Err(format!("ERR unknown command '{}'", a[0])),
        }
    }
    /// A tiny RESP2 server on 127.0.0.1 with the fake's data; MULTI … EXEC queued and run together.
    async fn fake(f: Arc<Mutex<Fake>>) -> u16 {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = l.local_addr().unwrap().port();
        tokio::spawn(async move {
            while let Ok((s, _)) = l.accept().await {
                let f = f.clone();
                tokio::spawn(async move {
                    let (r, mut w) = s.into_split();
                    let mut r = BufReader::new(r);
                    let (mut db, mut multi): (i64, Option<Vec<Vec<String>>>) = (0, None);
                    loop {
                        let mut line = String::new();
                        if r.read_line(&mut line).await.unwrap_or(0) == 0 { return }
                        let n: usize = line.trim().trim_start_matches('*').parse().unwrap_or(0);
                        let mut a = vec![];
                        for _ in 0..n {
                            let mut l = String::new(); r.read_line(&mut l).await.unwrap();
                            let len: usize = l.trim().trim_start_matches('$').parse().unwrap();
                            let mut b = vec![0u8; len + 2]; r.read_exact(&mut b).await.unwrap();
                            a.push(String::from_utf8_lossy(&b[..len]).into_owned());
                        }
                        if a.is_empty() { continue }
                        let up = a[0].to_uppercase();
                        let reply = if up == "MULTI" { multi = Some(vec![]); R::Ok }
                            else if up == "EXEC" { let q = multi.take().unwrap_or_default(); let mut f = f.lock().unwrap(); R::Arr(q.iter().map(|c| answer(&mut f, &mut db, c)).collect()) }
                            else if let Some(q) = multi.as_mut() { q.push(a); R::St("QUEUED") }
                            else { answer(&mut f.lock().unwrap(), &mut db, &a) };
                        let mut o = vec![]; enc(&reply, &mut o);
                        if w.write_all(&o).await.is_err() { return }
                    }
                });
            }
        });
        port
    }
    fn data() -> Arc<Mutex<Fake>> {
        let mut f = Fake::default();
        let d = f.dbs.entry(0).or_default();
        d.insert("greeting".into(), (FV::S("hello".into()), 100));
        d.insert("user:1".into(), (FV::H(vec![("name".into(), "Ada".into()), ("age".into(), "36".into())]), -1));
        d.insert("user:2".into(), (FV::H(vec![("name".into(), "Bob".into())]), -1));
        d.insert("queue:jobs".into(), (FV::L(vec!["a".into(), "b".into()]), -1));
        d.insert("note".into(), (FV::S("x".into()), -1));
        f.dbs.entry(3).or_default().insert("other".into(), (FV::S("in db3".into()), -1));
        Arc::new(Mutex::new(f))
    }
    fn cfg(db: &str, user: &str) -> DbConn { serde_json::from_value(json!({"id": "r", "name": "cache", "engine": "redis", "host": "127.0.0.1", "user": user, "database": db})).unwrap() }
    fn within<T>(f: impl std::future::Future<Output = T>) -> impl std::future::Future<Output = T> { async { tokio::time::timeout(Duration::from_secs(30), f).await.expect("the test hung") } }

    #[test]
    fn redis_cli_words_and_commands() {
        assert_eq!(split_args(r#"SET "a b" 'it\'s' "x\ny\x41""#).unwrap(), vec![vec!["SET".to_string(), "a b".into(), "it's".into(), "x\nyA".into()]]);
        assert_eq!(split_args("GET a\nGET b").unwrap().len(), 2);
        assert_eq!(split_args(r#"SET k """#).unwrap()[0][2], "", "an empty quoted word is a word");
        assert!(split_args(r#"GET "open"#).is_err());
        let s = classify("get user:1"); assert_eq!((s.kind, s.verb.as_str()), (Kind::Read, "GET"));
        assert_eq!(classify("SET a 1").kind, Kind::Write);
        let f = classify("FLUSHDB"); assert!(f.kind == Kind::Schema && f.no_where);
        assert_eq!(classify("config set maxmemory 1gb").verb, "CONFIG SET");
        assert_eq!(classify("config set maxmemory 1gb").kind, Kind::Schema);
        assert_eq!(classify("MEMORY USAGE k").kind, Kind::Read);
        assert_eq!(classify("MEMORY PURGE").kind, Kind::Write);
        assert_eq!(classify("XINFO STREAM s").kind, Kind::Read);
        assert_eq!(classify("CLIENT LIST").kind, Kind::Write, "CLIENT is not a known read");
        assert_eq!(classify("FOO.BAR x").kind, Kind::Write, "an unknown command is asked first");
        assert_eq!(classify("GET a\nDEL a").kind, Kind::Write, "the command that does the most decides");
        assert_eq!(pattern("user:*", ""), "user:*");
        assert_eq!(pattern("user:*", "ada"), "*ada*");
        assert_eq!(pattern("*", "s?ss:*"), "s?ss:*");
        assert_eq!(glob_escape("a*b"), "a\\*b");
        assert_eq!(db_index("db3"), Ok(3)); assert_eq!(db_index(""), Ok(0)); assert_eq!(db_index("7"), Ok(7)); assert!(db_index("x").is_err());
    }

    #[test]
    fn addresses_users_and_tunnels() {
        let c = conn_info(&cfg("db2", "app"), "127.0.0.1", 6380, "pw").unwrap();
        assert_eq!((c.redis_settings().db(), c.redis_settings().username(), c.redis_settings().password()), (2, Some("app"), Some("pw")));
        let mut u = cfg("", ""); u.host = "rediss://bob@cache.example.com:6390/4".into();
        let c = conn_info(&u, &u.host.clone(), 0, "pw").unwrap();
        assert!(matches!(c.addr(), ConnectionAddr::TcpTls { host, port: 6390, .. } if host == "cache.example.com"));
        assert_eq!((c.redis_settings().db(), c.redis_settings().username(), c.redis_settings().password()), (4, Some("bob"), Some("pw")));
        // through a tunnel: its local end, TLS kept
        let c = conn_info(&u, "127.0.0.1", 41000, "pw").unwrap();
        assert!(matches!(c.addr(), ConnectionAddr::TcpTls { host, port: 41000, .. } if host == "127.0.0.1"));
        u.host = "http://x".into();
        assert!(conn_info(&u, "x", 1, "").is_err());
    }

    #[tokio::test]
    async fn browse_page_run_and_change() { within(async {
        super::super::web::tls_default();
        let f = data();
        let port = fake(f.clone()).await;
        let closed = { let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); l.local_addr().unwrap().port() };
        assert!(Kv::connect(&cfg("", ""), "127.0.0.1", closed, "").await.err().is_some_and(|e| e.starts_with("Nothing answered")));
        let bad = Kv::connect(&cfg("", "app"), "127.0.0.1", port, "nope").await;
        assert!(bad.as_ref().err().is_some_and(|e| e.starts_with("The database refused the user or password")), "{:?}", bad.err());
        let mut k = Kv::connect(&cfg("", "app"), "127.0.0.1", port, "secret").await.unwrap();
        assert_eq!(k.databases().await.unwrap(), vec!["db0", "db3"]);

        let t = k.tables("db0").await.unwrap();
        assert_eq!(t[0], TableInfo { name: "*".into(), kind: "keys".into(), rows: Some(5), comment: String::new() });
        assert_eq!(t.iter().skip(1).map(|x| (x.name.as_str(), x.rows)).collect::<Vec<_>>(), vec![("queue:*", Some(1)), ("user:*", Some(2))]);

        let p = k.page("db0", "*", "", None, 0, 3).await.unwrap();
        assert_eq!(p.cols.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["key", "type", "ttl", "size", "value"]);
        assert_eq!((p.rows.len(), p.more, p.key_col, p.docs.len()), (3, true, Some(0), 3));
        let p = k.page("db0", "user:*", "", None, 0, 10).await.unwrap();
        assert_eq!(p.rows.iter().map(|r| r[0].clone().unwrap()).collect::<Vec<_>>(), vec!["user:1", "user:2"]);
        assert!(!p.more);
        assert_eq!(p.rows[0][1].as_deref(), Some("hash"));
        assert_eq!(p.rows[0][3].as_deref(), Some("2"));
        assert_eq!(p.rows[0][4].as_deref(), Some(r#"{"name":"Ada","age":"36"}"#));
        assert_eq!(serde_json::from_str::<J>(&p.docs[0]).unwrap(), json!({"name": "Ada", "age": "36"}));
        let p = k.page("db0", "*", "greet", None, 0, 10).await.unwrap();
        assert_eq!(p.rows, vec![vec![Some("greeting".into()), Some("string".into()), Some("100".into()), Some("5".into()), Some("hello".into())]]);
        assert_eq!(p.docs[0], "\"hello\"");
        let p = k.page("db0", "queue:*", "", None, 0, 10).await.unwrap();
        assert_eq!(p.rows[0][4].as_deref(), Some(r#"["a","b"]"#));
        assert_eq!(k.count("db0", "user:*", "").await.unwrap(), 2);
        assert_eq!(k.count("db0", "*", "").await.unwrap(), 5);
        assert_eq!(k.page("db3", "*", "", None, 0, 10).await.unwrap().rows[0][0].as_deref(), Some("other"));

        // the console: browsing never moves it (review 0.14.0: a change held for Commit ran in the browsed database);
        // SELECT 3 does
        assert_eq!(k.run("GET other", 100, 0).await.unwrap().rows, vec![vec![Some("(nil)".into())]], "still db0 after browsing db3");
        k.run("SELECT 3", 100, 0).await.unwrap();
        assert_eq!(k.run("GET other", 100, 0).await.unwrap().rows, vec![vec![Some("in db3".into())]]);
        k.run("SELECT 0", 100, 0).await.unwrap();
        assert_eq!(k.run("GET nothing", 100, 0).await.unwrap().rows, vec![vec![Some("(nil)".into())]]);
        let n = k.run("DBSIZE", 100, 0).await.unwrap(); assert_eq!((n.cols[0].ty.as_str(), n.rows[0][0].as_deref()), ("int", Some("5")));
        let a = k.run("LRANGE queue:jobs 0 -1", 100, 0).await.unwrap();
        assert_eq!(a.cols.iter().map(|c| c.name.as_str()).collect::<Vec<_>>(), vec!["#", "value"]);
        assert_eq!(a.rows, vec![vec![Some("1".into()), Some("a".into())], vec![Some("2".into()), Some("b".into())]]);
        let h = k.run("HGETALL user:1", 1, 0).await.unwrap();
        assert_eq!((h.cols[0].name.as_str(), h.rows.clone(), h.more), ("field", vec![vec![Some("name".into()), Some("Ada".into())]], true));
        k.run(r#"SET "spaced key" 'it\'s'"#, 100, 0).await.unwrap();
        assert_eq!(k.run(r#"GET "spaced key""#, 100, 0).await.unwrap().rows[0][0].as_deref(), Some("it's"));
        assert!(k.run("MONITOR", 100, 0).await.unwrap_err().contains("never ends"));
        assert!(k.run("SHUTDOWN", 100, 0).await.unwrap_err().contains("redis-cli"));
        assert!(k.run("NOPE", 100, 0).await.unwrap_err().contains("unknown command"));
        assert_eq!(k.read("SET a 1", 100, 0).await.unwrap_err(), "Not a read (SET): it needs permission to change data");
        assert!(k.read("GET greeting", 100, 0).await.is_ok());

        // changes: a string keeps its expiry; a hash field set to null goes; ttl; rename; delete
        let ch = |op: &str, key: Option<&str>, v: J| Change { op: op.into(), key: key.map(str::to_string), values: v.as_object().unwrap().clone() };
        assert_eq!(k.change("db0", "*", &ch("save", Some("greeting"), json!({"value": "hi"}))).await, Ok(1));
        assert!(matches!(f.lock().unwrap().dbs[&0].get("greeting"), Some((FV::S(s), 100)) if s == "hi"), "the value changed, its expiry kept");
        assert!(f.lock().unwrap().log.contains(&"SET greeting hi KEEPTTL".to_string()));
        k.change("db0", "user:*", &ch("save", Some("user:1"), json!({"value": {"age": null, "city": "Paris"}}))).await.unwrap();
        assert!(matches!(f.lock().unwrap().dbs[&0].get("user:1"), Some((FV::H(h), _)) if *h == vec![("name".to_string(), "Ada".to_string()), ("city".into(), "Paris".into())]));
        assert!(f.lock().unwrap().log.contains(&"HDEL user:1 age".to_string()));
        k.change("db0", "*", &ch("save", Some("note"), json!({"ttl": 60}))).await.unwrap();
        assert_eq!(f.lock().unwrap().dbs[&0]["note"].1, 60);
        k.change("db0", "*", &ch("save", Some("note"), json!({"ttl": -1}))).await.unwrap();
        assert_eq!(f.lock().unwrap().dbs[&0]["note"].1, -1);
        assert!(k.change("db0", "*", &ch("save", Some("note"), json!({"key": "greeting"}))).await.unwrap_err().contains("already exists"));
        k.change("db0", "*", &ch("save", Some("note"), json!({"key": "memo"}))).await.unwrap();
        assert!(f.lock().unwrap().dbs[&0].contains_key("memo") && !f.lock().unwrap().dbs[&0].contains_key("note"));
        k.change("db0", "*", &ch("save", Some("queue:jobs"), json!({"value": ["x", "y", "z"]}))).await.unwrap();
        assert!(matches!(f.lock().unwrap().dbs[&0].get("queue:jobs"), Some((FV::L(l), _)) if l.len() == 3), "a list replaced at once");
        k.change("db0", "*", &ch("save", None, json!({"key": "fresh", "type": "string", "value": "new", "ttl": 30}))).await.unwrap();
        assert!(matches!(f.lock().unwrap().dbs[&0].get("fresh"), Some((FV::S(s), 30)) if s == "new"));
        assert_eq!(k.change("db0", "*", &ch("delete", Some("memo"), json!({}))).await, Ok(1));
        assert!(!f.lock().unwrap().dbs[&0].contains_key("memo"));
        assert!(k.describe("db0", "user:*").await.unwrap().ddl.starts_with("Redis 7.2.4"));
    }).await }

    /// A real Redis or Valkey (TERN_REDIS_TEST=redis://:password@host:port): every value type browsed, the console,
    /// Claude's read, changes. Works in database 9, emptied at the start and the end.
    #[tokio::test]
    #[ignore]
    async fn live_types_console_and_changes() {
        let Ok(url) = std::env::var("TERN_REDIS_TEST") else { return };
        super::super::web::tls_default();
        let mut c = cfg("db9", ""); c.host = url.clone(); c.schema = Some("db9".into());
        let mut k = Kv::connect(&c, &url, 0, "").await.unwrap();
        k.run("FLUSHDB", 10, 0).await.unwrap();
        for cmd in ["SET s:1 hello", "EXPIRE s:1 500", "HSET h:1 name Ada age 36", "RPUSH l:1 a b c", "SADD set:1 x y", "ZADD z:1 1 one 2.5 two", "XADD x:1 * temp 20", "SET plain v"] { k.run(cmd, 10, 0).await.unwrap(); }
        assert!(k.databases().await.unwrap().contains(&"db9".to_string()));
        let t = k.tables("db9").await.unwrap();
        assert_eq!(t[0].rows, Some(7));
        assert_eq!(t.len(), 7, "{t:?}");
        let p = k.page("db9", "*", "", None, 0, 100).await.unwrap();
        let row = |k: &str| p.rows.iter().position(|r| r[0].as_deref() == Some(k)).unwrap();
        let (s, h, z, x, set) = (row("s:1"), row("h:1"), row("z:1"), row("x:1"), row("set:1"));
        assert!(p.rows[s][2].as_deref().unwrap().parse::<i64>().unwrap() > 400);
        assert_eq!(p.rows[h][4].as_deref(), Some(r#"{"name":"Ada","age":"36"}"#));
        assert_eq!(p.rows[z][4].as_deref(), Some(r#"[["one",1.0],["two",2.5]]"#));
        assert_eq!(p.rows[set][3].as_deref(), Some("2"));
        assert!(p.rows[x][4].as_deref().unwrap().contains("\"temp\":\"20\""), "{:?}", p.rows[x][4]);
        assert_eq!(p.rows[row("l:1")][4].as_deref(), Some(r#"["a","b","c"]"#));
        assert_eq!(k.page("db9", "*", "plai", None, 0, 10).await.unwrap().rows.len(), 1);
        assert_eq!(k.run("ZRANGE z:1 0 -1 WITHSCORES", 10, 0).await.unwrap().rows, vec![vec![Some("one".into()), Some("1".into())], vec![Some("two".into()), Some("2.5".into())]]);
        assert_eq!(k.run("HGETALL h:1", 10, 0).await.unwrap().rows.len(), 2);
        assert!(k.read("DEL plain", 10, 0).await.is_err());
        let ch = |op: &str, key: Option<&str>, v: J| Change { op: op.into(), key: key.map(str::to_string), values: v.as_object().unwrap().clone() };
        k.change("db9", "*", &ch("save", Some("s:1"), json!({"value": "bye"}))).await.unwrap();
        assert!(k.run("TTL s:1", 10, 0).await.unwrap().rows[0][0].as_deref().unwrap().parse::<i64>().unwrap() > 400, "KEEPTTL");
        k.change("db9", "*", &ch("save", Some("z:1"), json!({"value": [["three", 3]]}))).await.unwrap();
        assert_eq!(k.run("ZRANGE z:1 0 -1", 10, 0).await.unwrap().rows, vec![vec![Some("1".into()), Some("three".into())]]);
        k.change("db9", "*", &ch("save", Some("set:1"), json!({"value": ["q"], "ttl": 99}))).await.unwrap();
        assert_eq!(k.run("SMEMBERS set:1", 10, 0).await.unwrap().rows.len(), 1);
        k.change("db9", "*", &ch("save", None, json!({"key": "h:2", "type": "hash", "value": {"a": "1"}}))).await.unwrap();
        assert_eq!(k.run("HGET h:2 a", 10, 0).await.unwrap().rows[0][0].as_deref(), Some("1"));
        assert_eq!(k.change("db9", "*", &ch("delete", Some("h:2"), json!({}))).await, Ok(1));
        assert!(k.describe("db9", "*").await.unwrap().ddl.contains("db9: "));
        k.run("FLUSHDB", 10, 0).await.unwrap();
    }
}
