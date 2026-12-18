//! (0.14.0) MongoDB, as Studio 3T shows it: databases, collections (and views, time series), documents as a table and
//! as JSON, a query bar that takes a filter in mongosh's syntax, documents edited, and mongosh statements in the console
//! (`db.orders.find({status: 'paid'}).sort({total: -1})`, `show collections`, `use shop`). A statement is turned into
//! the server command it stands for (find, aggregate, update…) by pure code that tests check without a server; the
//! official driver runs it.
use super::config::DbConn;
use super::driver::{Change, Col, Column, Describe, Index, Rows, TableInfo};
use super::safety::{Kind, Statement};
use futures::TryStreamExt;
use mongodb::bson::{self, doc, oid::ObjectId, Bson, Document};
use mongodb::options::{ClientOptions, Credential, ServerAddress};
use mongodb::Client;
use std::time::{Duration, Instant};

/// Finding a server and connecting: no answer within this is an error.
const LIMIT: Duration = Duration::from_secs(15);
/// A page of the grid or a count: the server stops it after this.
const PAGE_MS: i64 = 30_000;

pub struct Mongo {
    client: Client,
    /// the console's database: the connection's own, then the last browsed, or `use <name>`
    db: String,
    /// the database of the connection's form (shown when the user may not list databases)
    home: String,
}

// ---------------------------------------------------------------------------------------------------------------------
// mongosh values

/// A reader of mongosh's values: { unquoted: keys, 'single' or "double" quotes, trailing commas, comments },
/// ObjectId("…"), ISODate("…"), new Date(…), NumberLong / NumberInt / NumberDecimal, UUID("…"), /regex/flags…
struct P { c: Vec<char>, i: usize }
impl P {
    fn new(s: &str) -> P { P { c: s.chars().collect(), i: 0 } }
    fn err(&self, what: &str) -> String { self.err_at(self.i, what) }
    fn err_at(&self, at: usize, what: &str) -> String {
        let before = &self.c[..at.min(self.c.len())];
        let line = before.iter().filter(|c| **c == '\n').count() + 1;
        let col = before.iter().rev().take_while(|c| **c != '\n').count() + 1;
        format!("{what} (line {line}, column {col})")
    }
    fn peek(&self) -> Option<char> { self.c.get(self.i).copied() }
    fn at(&self, s: &str) -> bool { s.chars().enumerate().all(|(n, ch)| self.c.get(self.i + n) == Some(&ch)) }
    /// Spaces and comments.
    fn ws(&mut self) {
        loop {
            while self.peek().is_some_and(char::is_whitespace) { self.i += 1; }
            if self.at("//") { while self.peek().is_some_and(|c| c != '\n') { self.i += 1; } }
            else if self.at("/*") { self.i += 2; while self.i < self.c.len() && !self.at("*/") { self.i += 1; } self.i = (self.i + 2).min(self.c.len()); }
            else { return }
        }
    }
    fn eat(&mut self, ch: char) -> bool { self.ws(); if self.peek() == Some(ch) { self.i += 1; true } else { false } }
    fn expect(&mut self, ch: char, what: &str) -> Result<(), String> { if self.eat(ch) { Ok(()) } else { Err(self.err(&format!("Expected {what}"))) } }
    fn ident(&mut self) -> Option<String> {
        let s = self.i;
        if !self.peek().is_some_and(|c| c.is_alphabetic() || c == '_' || c == '$') { return None }
        while self.peek().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '$') { self.i += 1; }
        Some(self.c[s..self.i].iter().collect())
    }
    /// The rest is only spaces, comments and `;`.
    fn end(&mut self) -> Result<(), String> { loop { self.ws(); if self.peek() == Some(';') { self.i += 1; } else { break } } if self.i < self.c.len() { Err(self.err("Unexpected text")) } else { Ok(()) } }

    fn value(&mut self) -> Result<Bson, String> {
        self.ws();
        let start = self.i;
        match self.peek() {
            None => Err(self.err("Expected a value")),
            Some('{') => Ok(Bson::Document(self.object()?)),
            Some('[') => {
                self.i += 1;
                let mut a = vec![];
                loop { if self.eat(']') { break } a.push(self.value()?); if !self.eat(',') { self.expect(']', "] or ,")?; break } }
                Ok(Bson::Array(a))
            }
            Some(q @ ('"' | '\'' | '`')) => { self.i += 1; Ok(Bson::String(self.string(q)?)) }
            Some('/') => self.regex(),
            Some(c) if c.is_ascii_digit() || c == '-' || c == '+' || c == '.' => {
                if c == '-' && self.c.get(self.i + 1..self.i + 9).is_some_and(|s| s.iter().collect::<String>() == "Infinity") { self.i += 9; return Ok(Bson::Double(f64::NEG_INFINITY)) }
                self.number()
            }
            Some(_) => {
                let Some(mut w) = self.ident() else { return Err(self.err("Expected a value")) };
                if w == "new" { self.ws(); w = self.ident().ok_or_else(|| self.err("Expected a name after new"))?; }
                match w.as_str() {
                    "true" => Ok(Bson::Boolean(true)), "false" => Ok(Bson::Boolean(false)), "null" | "undefined" => Ok(Bson::Null),
                    "NaN" => Ok(Bson::Double(f64::NAN)), "Infinity" => Ok(Bson::Double(f64::INFINITY)),
                    "MinKey" | "MaxKey" => { self.ws(); if self.peek() == Some('(') { self.args()?; } Ok(if w == "MinKey" { Bson::MinKey } else { Bson::MaxKey }) }
                    _ => { self.ws(); if self.peek() != Some('(') { return Err(self.err_at(start, &format!("Unknown name: {w}"))) } let a = self.args()?; constructor(&w, a).map_err(|e| self.err_at(start, &e)) }
                }
            }
        }
    }
    fn object(&mut self) -> Result<Document, String> {
        self.expect('{', "{")?;
        let mut d = Document::new();
        loop {
            self.ws();
            if self.eat('}') { break }
            let k = match self.peek() {
                Some(q @ ('"' | '\'' | '`')) => { self.i += 1; self.string(q)? }
                Some(c) if c.is_ascii_digit() => { let s = self.i; while self.peek().is_some_and(|c| c.is_ascii_alphanumeric() || c == '.') { self.i += 1; } self.c[s..self.i].iter().collect() }
                _ => { let mut k = self.ident().ok_or_else(|| self.err("Expected a field name"))?; while self.peek() == Some('.') { self.i += 1; k.push('.'); k.push_str(&self.ident().ok_or_else(|| self.err("Expected a field name after ."))?); } k }
            };
            self.expect(':', ": after the field name")?;
            let v = self.value()?;
            d.insert(k, v);
            if !self.eat(',') { self.expect('}', "} or ,")?; break }
        }
        Ok(d)
    }
    /// After the opening quote.
    fn string(&mut self, q: char) -> Result<String, String> {
        let start = self.i - 1;
        let mut s = String::new();
        loop {
            let Some(c) = self.peek() else { return Err(self.err_at(start, "A quote is not closed")) };
            self.i += 1;
            if c == q { return Ok(s) }
            if c != '\\' { s.push(c); continue }
            let Some(e) = self.peek() else { return Err(self.err_at(start, "A quote is not closed")) };
            self.i += 1;
            match e {
                'n' => s.push('\n'), 't' => s.push('\t'), 'r' => s.push('\r'), 'b' => s.push('\u{8}'), 'f' => s.push('\u{c}'), 'v' => s.push('\u{b}'), '0' => s.push('\0'),
                '\n' => {}
                'x' | 'u' => {
                    let hex: String = if e == 'u' && self.peek() == Some('{') { let s0 = self.i + 1; while self.peek().is_some_and(|c| c != '}') { self.i += 1; } let h = self.c[s0..self.i].iter().collect(); self.i += 1; h }
                        else { let n = if e == 'x' { 2 } else { 4 }; let h: String = self.c.get(self.i..self.i + n).map(|x| x.iter().collect()).unwrap_or_default(); self.i += n; h };
                    let ch = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32).ok_or_else(|| self.err(&format!("Not a character code: \\{e}{hex}")))?;
                    s.push(ch);
                }
                o => s.push(o),
            }
        }
    }
    fn number(&mut self) -> Result<Bson, String> {
        let s = self.i;
        if matches!(self.peek(), Some('-' | '+')) { self.i += 1; }
        if self.at("0x") || self.at("0X") {
            self.i += 2; let h = self.i; while self.peek().is_some_and(|c| c.is_ascii_hexdigit()) { self.i += 1; }
            let v = i64::from_str_radix(&self.c[h..self.i].iter().collect::<String>(), 16).map_err(|_| self.err_at(s, "Not a number"))?;
            let v = if self.c[s] == '-' { -v } else { v };
            return Ok(i32::try_from(v).map(Bson::Int32).unwrap_or(Bson::Int64(v)))
        }
        while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.' || c == '_') { self.i += 1; }
        if matches!(self.peek(), Some('e' | 'E')) { self.i += 1; if matches!(self.peek(), Some('-' | '+')) { self.i += 1; } while self.peek().is_some_and(|c| c.is_ascii_digit()) { self.i += 1; } }
        let t: String = self.c[s..self.i].iter().filter(|c| **c != '_').collect();
        if !t.contains(['.', 'e', 'E']) { if let Ok(v) = t.parse::<i64>() { return Ok(i32::try_from(v).map(Bson::Int32).unwrap_or(Bson::Int64(v))) } }
        t.parse::<f64>().map(Bson::Double).map_err(|_| self.err_at(s, &format!("Not a number: {t}")))
    }
    fn regex(&mut self) -> Result<Bson, String> {
        let start = self.i;
        self.i += 1;
        let (mut p, mut class) = (String::new(), false);
        loop {
            let Some(c) = self.peek() else { return Err(self.err_at(start, "A /regex/ is not closed")) };
            self.i += 1;
            match c {
                '\\' => { let n = self.peek().ok_or_else(|| self.err_at(start, "A /regex/ is not closed"))?; self.i += 1; if n != '/' { p.push('\\'); } p.push(n); }
                '[' => { class = true; p.push(c); } ']' => { class = false; p.push(c); }
                '/' if !class => break,
                '\n' => return Err(self.err_at(start, "A /regex/ is not closed")),
                c => p.push(c),
            }
        }
        let f = self.ident().unwrap_or_default();
        Ok(regex(&p, &f))
    }
    /// ( value, value… )
    fn args(&mut self) -> Result<Vec<Bson>, String> {
        self.expect('(', "(")?;
        let mut a = vec![];
        loop { if self.eat(')') { break } a.push(self.value()?); if !self.eat(',') { self.expect(')', ") or ,")?; break } }
        Ok(a)
    }
}
fn regex(p: &str, flags: &str) -> Bson { let mut f: Vec<char> = flags.chars().filter(|c| "imxslu".contains(*c)).collect(); f.sort_unstable(); Bson::RegularExpression(bson::Regex { pattern: p.to_string(), options: f.into_iter().collect() }) }
/// A date as mongosh's ISODate takes it: "2024-05-01", "2024-05-01T10:00:00", "…Z", "…+02:00" (no zone: UTC).
fn date(s: &str) -> Result<bson::DateTime, String> {
    let t = s.trim().replacen(' ', "T", 1);
    let tries = [t.clone(), format!("{t}Z"), format!("{t}T00:00:00Z"), format!("{t}:00Z")];
    tries.iter().find_map(|x| bson::DateTime::parse_rfc3339_str(x).ok()).ok_or_else(|| format!("Not a date: {s} (for example \"2024-05-01T10:00:00Z\")"))
}
fn constructor(name: &str, a: Vec<Bson>) -> Result<Bson, String> {
    let s0 = || match a.first() { Some(Bson::String(s)) => Ok(s.clone()), Some(b) => Ok(b.to_string()), None => Err(format!("{name}() needs a value")) };
    Ok(match name {
        "ObjectId" | "ObjectID" => match a.first() { None => Bson::ObjectId(ObjectId::new()), Some(_) => { let s = s0()?; Bson::ObjectId(ObjectId::parse_str(s.trim()).map_err(|_| format!("Not an ObjectId: {s} (24 hex digits)"))?) } },
        "ISODate" | "Date" => match a.first() {
            None => Bson::DateTime(bson::DateTime::now()),
            Some(Bson::String(s)) => Bson::DateTime(date(s)?),
            Some(Bson::Int32(n)) => Bson::DateTime(bson::DateTime::from_millis(*n as i64)), Some(Bson::Int64(n)) => Bson::DateTime(bson::DateTime::from_millis(*n)),
            Some(Bson::Double(n)) => Bson::DateTime(bson::DateTime::from_millis(*n as i64)),
            Some(b) => return Err(format!("Not a date: {b}")),
        },
        "NumberLong" | "Long" => match a.first() { Some(Bson::Int32(n)) => Bson::Int64(*n as i64), Some(Bson::Int64(n)) => Bson::Int64(*n), Some(Bson::Double(f)) => Bson::Int64(*f as i64), _ => Bson::Int64(s0()?.trim().parse().map_err(|_| format!("Not a whole number: {}", s0().unwrap_or_default()))?) },
        "NumberInt" | "Int32" => match a.first() { Some(Bson::Int32(n)) => Bson::Int32(*n), Some(Bson::Double(f)) => Bson::Int32(*f as i32), _ => Bson::Int32(s0()?.trim().parse().map_err(|_| format!("Not a 32-bit whole number: {}", s0().unwrap_or_default()))?) },
        "Double" => match a.first() { Some(Bson::Int32(n)) => Bson::Double(*n as f64), Some(Bson::Int64(n)) => Bson::Double(*n as f64), Some(Bson::Double(f)) => Bson::Double(*f), _ => Bson::Double(s0()?.trim().parse().map_err(|_| "Not a number".to_string())?) },
        "NumberDecimal" | "Decimal128" => { let s = s0()?; Bson::Decimal128(s.trim().parse().map_err(|_| format!("Not a decimal: {s}"))?) }
        "UUID" => match a.first() { None => Bson::Binary(bson::Binary::from_uuid(bson::Uuid::new())), Some(_) => { let s = s0()?; Bson::Binary(bson::Binary::from_uuid(bson::Uuid::parse_str(s.trim()).map_err(|_| format!("Not a UUID: {s}"))?)) } },
        "Timestamp" => {
            let n = |b: Option<&Bson>| -> u32 { match b { Some(Bson::Int32(n)) => *n as u32, Some(Bson::Int64(n)) => *n as u32, Some(Bson::Double(f)) => *f as u32, _ => 0 } };
            match a.first() { Some(Bson::Document(d)) => Bson::Timestamp(bson::Timestamp { time: n(d.get("t")), increment: n(d.get("i")) }), _ => Bson::Timestamp(bson::Timestamp { time: n(a.first()), increment: n(a.get(1)) }) }
        }
        "BinData" => {
            let sub = match a.first() { Some(Bson::Int32(n)) => *n as u8, _ => 0 };
            let b64 = match a.get(1) { Some(Bson::String(s)) => s.clone(), _ => return Err("BinData(subtype, \"base64\")".into()) };
            Bson::Binary(bson::Binary::from_base64(&b64, bson::spec::BinarySubtype::from(sub)).map_err(|e| format!("Not base64: {e}"))?)
        }
        "RegExp" => regex(&s0()?, match a.get(1) { Some(Bson::String(f)) => f, _ => "" }),
        _ => return Err(format!("Unknown name: {name}")),
    })
}
/// One mongosh value (a filter, a document…) from text.
pub fn parse_value(text: &str) -> Result<Bson, String> { let mut p = P::new(text); let v = p.value()?; p.end()?; Ok(v) }
/// A filter document; `status: 'paid'` without braces is taken as `{status: 'paid'}`; empty: every document.
pub fn parse_filter(text: &str) -> Result<Document, String> {
    let t = text.trim();
    if t.is_empty() { return Ok(Document::new()) }
    let t = if t.starts_with('{') { t.to_string() } else { format!("{{{t}}}") };
    match parse_value(&t)? { Bson::Document(d) => Ok(d), _ => Err("A filter is a document: {field: value}".into()) }
}

/// A value written back in mongosh's syntax (an _id shown, an inserted id): ObjectId("…"), ISODate("…"), 'text'…
pub fn shell(b: &Bson) -> String {
    let key = |k: &str| if !k.is_empty() && k.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$') && !k.starts_with(|c: char| c.is_ascii_digit()) { k.to_string() } else { serde_json::to_string(k).unwrap_or_default() };
    match b {
        Bson::ObjectId(o) => format!("ObjectId(\"{}\")", o.to_hex()),
        Bson::DateTime(d) => format!("ISODate(\"{}\")", d.try_to_rfc3339_string().unwrap_or_else(|_| d.timestamp_millis().to_string())),
        Bson::Int64(n) => format!("NumberLong({n})"),
        Bson::Decimal128(d) => format!("NumberDecimal(\"{d}\")"),
        Bson::Binary(x) if x.subtype == bson::spec::BinarySubtype::Uuid => x.to_uuid().map(|u| format!("UUID(\"{u}\")")).unwrap_or_else(|_| b.clone().into_relaxed_extjson().to_string()),
        Bson::String(s) => serde_json::to_string(s).unwrap_or_default(),
        Bson::Int32(n) => n.to_string(),
        Bson::Double(f) => if f.is_finite() && f.fract() == 0.0 && f.abs() < 1e15 { format!("{f:.1}") } else { f.to_string() },
        Bson::Boolean(x) => x.to_string(),
        Bson::Null | Bson::Undefined => "null".into(),
        Bson::RegularExpression(r) => format!("/{}/{}", r.pattern.replace('/', "\\/"), r.options),
        Bson::Document(d) => format!("{{{}}}", d.iter().map(|(k, v)| format!("{}: {}", key(k), shell(v))).collect::<Vec<_>>().join(", ")),
        Bson::Array(a) => format!("[{}]", a.iter().map(shell).collect::<Vec<_>>().join(", ")),
        b => b.clone().into_relaxed_extjson().to_string(),
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// statements

/// A call in a chain: `.find({…})`.
#[derive(Clone, Debug, PartialEq)]
pub struct Call { pub name: String, pub args: Vec<Bson> }
/// One mongosh statement.
#[derive(Clone, Debug, PartialEq)]
pub enum Stmt {
    ShowDbs, ShowCollections, Use(String),
    /// db[.getSiblingDB(db)][.coll].method(…)[.chained(…)…]
    Db { db: Option<String>, coll: Option<String>, calls: Vec<Call> },
}
pub fn parse_stmt(text: &str) -> Result<Stmt, String> {
    let mut p = P::new(text);
    p.ws();
    let start = p.i;
    let word = p.ident().unwrap_or_default();
    match word.as_str() {
        "show" => { p.ws(); let w = p.ident().unwrap_or_default(); p.end()?; match w.as_str() { "dbs" | "databases" => Ok(Stmt::ShowDbs), "collections" | "tables" => Ok(Stmt::ShowCollections), _ => Err("show dbs or show collections".into()) } }
        "use" => {
            p.ws(); let s = p.i;
            while p.peek().is_some_and(|c| !c.is_whitespace() && c != ';') { p.i += 1; }
            let name: String = p.c[s..p.i].iter().collect();
            let name = name.trim_matches(|c| c == '"' || c == '\'').to_string();
            if name.is_empty() { return Err(p.err("use <database>")) }
            p.end()?; Ok(Stmt::Use(name))
        }
        "db" => {
            let (mut db, mut coll, mut calls) = (None, None::<String>, vec![]);
            loop {
                p.ws();
                if p.peek() == Some('.') {
                    p.i += 1; p.ws();
                    let name = p.ident().ok_or_else(|| p.err("Expected a name after ."))?;
                    p.ws();
                    if p.peek() == Some('(') {
                        let args = p.args()?;
                        if calls.is_empty() && coll.is_none() && (name == "getCollection" || name == "getSiblingDB") {
                            let Some(Bson::String(s)) = args.first() else { return Err(format!("{name}() needs a name in quotes")) };
                            if name == "getCollection" { coll = Some(s.clone()); } else { db = Some(s.clone()); }
                            continue
                        }
                        calls.push(Call { name, args });
                    } else if calls.is_empty() { coll = Some(match coll { Some(c) => format!("{c}.{name}"), None => name }); }
                    else { return Err(p.err(&format!("Expected ( after {name}"))) }
                } else if p.peek() == Some('[') && calls.is_empty() {
                    p.i += 1;
                    let Bson::String(s) = p.value()? else { return Err(p.err("Expected a collection name in quotes")) };
                    p.expect(']', "]")?;
                    coll = Some(s);
                } else { break }
            }
            p.end()?;
            if calls.is_empty() { return Err(format!("Add a method, for example db.{}.find()", coll.as_deref().unwrap_or("orders"))) }
            Ok(Stmt::Db { db, coll, calls })
        }
        _ => Err(p.err_at(start, "Expected db.<collection>.<method>(…), show dbs, show collections or use <database>")),
    }
}

/// How a command's answer becomes rows.
#[derive(Clone, Debug, PartialEq)]
pub enum Out {
    /// documents from a cursor (find, aggregate, listIndexes…)
    Cursor,
    /// one answer document (a cursor's first batch inside it shown as rows)
    Doc,
    /// a count: the first document's `n` (aggregate) or the answer's `n`
    Count,
    /// distinct's values
    Values,
    /// the ids given to the inserted documents
    Inserted(Vec<Bson>),
    Updated, Deleted,
    /// findAndModify's document
    Modified,
    /// collection names
    Names,
    /// listDatabases
    Dbs,
}
/// A statement as the command the server runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan { pub admin: bool, pub db: Option<String>, pub cmd: Document, pub out: Out, /** rows kept */ pub cap: usize, pub verb: String }

fn doc_arg(a: &[Bson], i: usize, what: &str) -> Result<Document, String> {
    match a.get(i) { None | Some(Bson::Null) => Ok(Document::new()), Some(Bson::Document(d)) => Ok(d.clone()), Some(b) => Err(format!("{what} should be a document {{…}}, not {}", shell(b))) }
}
fn has_operators(d: &Document) -> bool { d.keys().next().is_some_and(|k| k.starts_with('$')) }
/// Options a write passes on (upsert, arrayFilters, collation, hint…), as the server's update/delete statement takes them.
fn merge(into: &mut Document, opts: &Document, keep: &[&str]) { for (k, v) in opts { if keep.contains(&k.as_str()) { into.insert(k.clone(), v.clone()); } } }
/// mongosh's default index name: a_1_b_-1.
fn index_name(keys: &Document) -> String { keys.iter().map(|(k, v)| format!("{k}_{}", match v { Bson::String(s) => s.clone(), Bson::Double(f) => format!("{}", *f as i64), b => b.to_string() })).collect::<Vec<_>>().join("_") }
fn ends_in_write(pipeline: &[Bson]) -> bool { pipeline.iter().any(|s| matches!(s, Bson::Document(d) if d.contains_key("$out") || d.contains_key("$merge"))) }

/// The command of a statement; `cap`: rows kept (one more is asked to know there are more); `max_ms`: the server's
/// time limit for reads.
pub fn plan(st: &Stmt, cap: usize, max_ms: Option<i64>) -> Result<Plan, String> {
    let p = |cmd: Document, out: Out, verb: &str| Plan { admin: false, db: None, cmd, out, cap, verb: verb.into() };
    let (db, coll, calls) = match st {
        Stmt::ShowDbs => return Ok(Plan { admin: true, ..p(doc! {"listDatabases": 1, "authorizedDatabases": true}, Out::Dbs, "show") }),
        Stmt::ShowCollections => return Ok(p(doc! {"listCollections": 1, "nameOnly": true, "authorizedCollections": true}, Out::Names, "show")),
        Stmt::Use(_) => return Err("use is not a command".into()),
        Stmt::Db { db, coll, calls } => (db, coll, calls),
    };
    // .explain() before or after the method
    let explain = calls.iter().find(|c| c.name == "explain").map(|c| match c.args.first() { Some(Bson::String(v)) => v.clone(), Some(Bson::Boolean(true)) => "allPlansExecution".into(), _ => "queryPlanner".into() });
    let calls: Vec<&Call> = calls.iter().filter(|c| c.name != "explain").collect();
    let Some(m) = calls.first() else { return Err("Add a method after explain(), for example .find()".into()) };
    let a = &m.args;
    let verb = if explain.is_some() { "explain".to_string() } else { m.name.clone() };
    let mut plan = match coll {
        None => {
            // methods of the database
            let (cmd, out, admin) = match m.name.as_str() {
                "getCollectionNames" => (doc! {"listCollections": 1, "nameOnly": true, "authorizedCollections": true}, Out::Names, false),
                "getCollectionInfos" => (doc! {"listCollections": 1, "filter": doc_arg(a, 0, "The filter")?}, Out::Cursor, false),
                "createCollection" => { let Some(Bson::String(n)) = a.first() else { return Err("createCollection('name', {options})".into()) }; let mut c = doc! {"create": n}; c.extend(doc_arg(a, 1, "The options")?); (c, Out::Doc, false) }
                "createView" => {
                    let (Some(Bson::String(n)), Some(Bson::String(on))) = (a.first(), a.get(1)) else { return Err("createView('name', 'source', [pipeline])".into()) };
                    let pl = match a.get(2) { Some(Bson::Array(x)) => x.clone(), _ => vec![] };
                    (doc! {"create": n, "viewOn": on, "pipeline": pl}, Out::Doc, false)
                }
                "dropDatabase" => (doc! {"dropDatabase": 1}, Out::Doc, false),
                "runCommand" | "adminCommand" => {
                    let c = match a.first() { Some(Bson::Document(d)) => d.clone(), Some(Bson::String(s)) => doc! {s: 1}, _ => return Err(format!("{}({{command: 1}})", m.name)) };
                    (c, Out::Doc, m.name == "adminCommand")
                }
                "stats" => (doc! {"dbStats": 1}, Out::Doc, false),
                "serverStatus" => (doc! {"serverStatus": 1}, Out::Doc, true),
                "version" | "buildInfo" => (doc! {"buildInfo": 1}, Out::Doc, true),
                "hostInfo" => (doc! {"hostInfo": 1}, Out::Doc, true),
                n => return Err(format!("db.{n}() is not supported here (a collection's method needs its name: db.<collection>.{n}(…))")),
            };
            Plan { admin, ..p(cmd, out, &verb) }
        }
        Some(c) => {
            let c = c.as_str();
            let (cmd, out) = match m.name.as_str() {
                "find" | "findOne" => {
                    let mut f = doc! {"find": c, "filter": doc_arg(a, 0, "The filter")?};
                    let pr = doc_arg(a, 1, "The projection")?;
                    if !pr.is_empty() { f.insert("projection", pr); }
                    let mut limit: Option<i64> = if m.name == "findOne" { Some(1) } else { None };
                    for ch in &calls[1..] {
                        let v = ch.args.first().cloned().unwrap_or(Bson::Null);
                        let n = || match &v { Bson::Int32(n) => Ok(*n as i64), Bson::Int64(n) => Ok(*n), Bson::Double(f) => Ok(*f as i64), b => Err(format!(".{}() takes a number, not {}", ch.name, shell(b))) };
                        match ch.name.as_str() {
                            "sort" => { f.insert("sort", doc_arg(&ch.args, 0, "The sort")?); }
                            "limit" => { let n = n()?; limit = if n == 0 { None } else { Some(n.abs()) }; }
                            "skip" => { f.insert("skip", n()?); }
                            "projection" | "project" => { f.insert("projection", doc_arg(&ch.args, 0, "The projection")?); }
                            "hint" => { f.insert("hint", v); }
                            "collation" => { f.insert("collation", v); }
                            "maxTimeMS" => { f.insert("maxTimeMS", n()?); }
                            "comment" => { f.insert("comment", v); }
                            "allowDiskUse" => { f.insert("allowDiskUse", true); }
                            "batchSize" | "toArray" | "pretty" => {}
                            other => return Err(format!(".{other}() is not supported after find here")),
                        }
                    }
                    let want = (cap as i64 + 1).max(1);
                    let lim = limit.map(|l| l.min(want)).unwrap_or(want);
                    f.insert("limit", lim);
                    f.insert("batchSize", lim);
                    if m.name == "findOne" { f.insert("singleBatch", true); }
                    (f, Out::Cursor)
                }
                "aggregate" => {
                    let pipeline: Vec<Bson> = match a.first() { Some(Bson::Array(x)) => x.clone(), Some(Bson::Document(_)) => a.iter().take_while(|x| matches!(x, Bson::Document(d) if d.keys().next().is_some_and(|k| k.starts_with('$')))).cloned().collect(), None => vec![], Some(b) => return Err(format!("aggregate takes a pipeline [ … ], not {}", shell(b))) };
                    let opts = if matches!(a.first(), Some(Bson::Array(_))) { doc_arg(a, 1, "The options")? } else { Document::new() };
                    let mut g = doc! {"aggregate": c, "pipeline": pipeline.clone(), "cursor": {"batchSize": (cap as i64 + 1)}};
                    if ends_in_write(&pipeline) { g.insert("cursor", Document::new()); }
                    merge(&mut g, &opts, &["allowDiskUse", "collation", "hint", "let", "comment", "maxTimeMS", "bypassDocumentValidation"]);
                    (g, Out::Cursor)
                }
                "countDocuments" => {
                    let o = doc_arg(a, 1, "The options")?;
                    let mut pl = vec![Bson::Document(doc! {"$match": doc_arg(a, 0, "The filter")?})];
                    if let Some(s) = o.get("skip") { pl.push(Bson::Document(doc! {"$skip": s.clone()})); }
                    if let Some(l) = o.get("limit") { pl.push(Bson::Document(doc! {"$limit": l.clone()})); }
                    pl.push(Bson::Document(doc! {"$group": {"_id": 1, "n": {"$sum": 1}}}));
                    let mut g = doc! {"aggregate": c, "pipeline": pl, "cursor": {}};
                    merge(&mut g, &o, &["hint", "collation", "maxTimeMS"]);
                    (g, Out::Count)
                }
                "count" => (doc! {"count": c, "query": doc_arg(a, 0, "The filter")?}, Out::Count),
                "estimatedDocumentCount" => (doc! {"count": c}, Out::Count),
                "distinct" => { let Some(Bson::String(k)) = a.first() else { return Err("distinct('field', {filter})".into()) }; (doc! {"distinct": c, "key": k, "query": doc_arg(a, 1, "The filter")?}, Out::Values) }
                "insertOne" | "insertMany" | "insert" => {
                    let docs: Vec<Document> = match (m.name.as_str(), a.first()) {
                        ("insertOne", Some(Bson::Document(d))) | ("insert", Some(Bson::Document(d))) => vec![d.clone()],
                        ("insertMany", Some(Bson::Array(x))) | ("insert", Some(Bson::Array(x))) => x.iter().map(|b| match b { Bson::Document(d) => Ok(d.clone()), b => Err(format!("Not a document: {}", shell(b))) }).collect::<Result<_, _>>()?,
                        _ => return Err(format!("{}({})", m.name, if m.name == "insertMany" { "[{…}, {…}]" } else { "{…}" })),
                    };
                    // ids are given here (as the drivers do), so they can be shown
                    let docs: Vec<Document> = docs.into_iter().map(|d| if d.contains_key("_id") { d } else { let mut n = doc! {"_id": ObjectId::new()}; n.extend(d); n }).collect();
                    let ids = docs.iter().filter_map(|d| d.get("_id").cloned()).collect();
                    let mut i = doc! {"insert": c, "documents": docs};
                    merge(&mut i, &doc_arg(a, 1, "The options")?, &["ordered", "bypassDocumentValidation", "comment"]);
                    (i, Out::Inserted(ids))
                }
                "updateOne" | "updateMany" | "update" | "replaceOne" => {
                    let q = doc_arg(a, 0, "The filter")?;
                    let u = a.get(1).cloned().ok_or_else(|| format!("{}(filter, {})", m.name, if m.name == "replaceOne" { "document" } else { "{$set: {…}}" }))?;
                    match (&u, m.name.as_str()) {
                        (Bson::Document(d), "replaceOne") if has_operators(d) => return Err("A replacement is a whole document, without $set and the like (use updateOne for those)".into()),
                        (Bson::Document(d), "updateOne" | "updateMany") if !has_operators(d) => return Err("An update needs operators such as {$set: {…}} (use replaceOne to replace the whole document)".into()),
                        (Bson::Array(_), "replaceOne") | (Bson::Document(_), _) | (Bson::Array(_), _) => {}
                        (b, _) => return Err(format!("Not an update: {}", shell(b))),
                    }
                    let o = doc_arg(a, 2, "The options")?;
                    let multi = m.name == "updateMany" || (m.name == "update" && o.get_bool("multi").unwrap_or(false));
                    let mut s = doc! {"q": q, "u": u, "multi": multi};
                    merge(&mut s, &o, &["upsert", "arrayFilters", "collation", "hint"]);
                    (doc! {"update": c, "updates": [s]}, Out::Updated)
                }
                "deleteOne" | "deleteMany" | "remove" => {
                    let one = m.name == "deleteOne" || (m.name == "remove" && matches!(a.get(1), Some(Bson::Boolean(true))) || matches!(a.get(1), Some(Bson::Document(d)) if d.get_bool("justOne").unwrap_or(false)));
                    let mut s = doc! {"q": doc_arg(a, 0, "The filter")?, "limit": if one { 1 } else { 0 }};
                    if let Some(Bson::Document(o)) = a.get(1) { merge(&mut s, o, &["collation", "hint"]); }
                    (doc! {"delete": c, "deletes": [s]}, Out::Deleted)
                }
                "findOneAndUpdate" | "findOneAndReplace" | "findOneAndDelete" => {
                    let mut f = doc! {"findAndModify": c, "query": doc_arg(a, 0, "The filter")?};
                    let o = if m.name == "findOneAndDelete" { f.insert("remove", true); doc_arg(a, 1, "The options")? } else {
                        let u = a.get(1).cloned().ok_or_else(|| format!("{}(filter, update)", m.name))?;
                        if let Bson::Document(d) = &u { if m.name == "findOneAndReplace" && has_operators(d) { return Err("A replacement is a whole document, without $set and the like".into()) } if m.name == "findOneAndUpdate" && !has_operators(d) { return Err("An update needs operators such as {$set: {…}}".into()) } }
                        f.insert("update", u);
                        doc_arg(a, 2, "The options")?
                    };
                    let new = o.get_str("returnDocument").map(|r| r == "after").unwrap_or(false) || o.get_bool("returnNewDocument").unwrap_or(false);
                    if m.name != "findOneAndDelete" { f.insert("new", new); }
                    if let Some(p) = o.get("projection") { f.insert("fields", p.clone()); }
                    merge(&mut f, &o, &["sort", "upsert", "arrayFilters", "collation", "hint", "maxTimeMS"]);
                    (f, Out::Modified)
                }
                "bulkWrite" => return Err("bulkWrite is not run here: write each change as its own statement (insertOne, updateOne…)".into()),
                "createIndex" | "createIndexes" => {
                    let keys: Vec<Document> = match (m.name.as_str(), a.first()) {
                        ("createIndex", Some(Bson::Document(d))) => vec![d.clone()],
                        ("createIndexes", Some(Bson::Array(x))) => x.iter().filter_map(|b| b.as_document().cloned()).collect(),
                        _ => return Err(format!("{}({})", m.name, if m.name == "createIndex" { "{field: 1}, {options}" } else { "[{field: 1}, …]" })),
                    };
                    let o = doc_arg(a, 1, "The options")?;
                    let idx: Vec<Document> = keys.into_iter().map(|k| { let mut i = doc! {"key": k.clone(), "name": o.get_str("name").map(str::to_string).unwrap_or_else(|_| index_name(&k))}; for (n, v) in &o { if n != "name" { i.insert(n.clone(), v.clone()); } } i }).collect();
                    (doc! {"createIndexes": c, "indexes": idx}, Out::Doc)
                }
                "dropIndex" | "dropIndexes" => (doc! {"dropIndexes": c, "index": a.first().cloned().unwrap_or(Bson::String("*".into()))}, Out::Doc),
                "drop" => (doc! {"drop": c}, Out::Doc),
                "getIndexes" | "getIndices" | "getIndexSpecs" => (doc! {"listIndexes": c}, Out::Cursor),
                "stats" => (doc! {"collStats": c}, Out::Doc),
                "renameCollection" => {
                    let Some(Bson::String(to)) = a.first() else { return Err("renameCollection('new name')".into()) };
                    let d = db.clone().unwrap_or_default();
                    let mut r = doc! {"renameCollection": format!("{d}.{c}"), "to": format!("{d}.{to}")};
                    if let Some(Bson::Boolean(b)) = a.get(1) { r.insert("dropTarget", *b); }
                    return Ok(Plan { admin: true, ..p(r, Out::Doc, &verb) })
                }
                n => return Err(format!("{n}() is not supported here")),
            };
            if m.name != "find" && m.name != "findOne" && calls.len() > 1 { return Err(format!(".{}() is not supported after {}()", calls[1].name, m.name)) }
            p(cmd, out, &verb)
        }
    };
    plan.db = db.clone();
    if let Some(v) = explain {
        if !matches!(plan.cmd.keys().next().map(String::as_str), Some("find" | "aggregate" | "count" | "distinct" | "update" | "delete" | "findAndModify")) { return Err(format!("{}() has no plan to explain", m.name)) }
        let mut inner = plan.cmd.clone();
        inner.remove("batchSize");
        plan.cmd = doc! {"explain": inner, "verbosity": v};
        plan.out = Out::Doc;
    } else if let Some(ms) = max_ms.filter(|ms| *ms > 0) {
        if matches!(plan.cmd.keys().next().map(String::as_str), Some("find" | "aggregate" | "count" | "distinct")) && !plan.cmd.contains_key("maxTimeMS") { plan.cmd.insert("maxTimeMS", ms); }
    }
    Ok(plan)
}

/// What a command does: Read, Write or Schema.
fn command_kind(cmd: &Document) -> Kind {
    let name = cmd.keys().next().map(|k| k.to_lowercase()).unwrap_or_default();
    match name.as_str() {
        "aggregate" => match cmd.get_array("pipeline") { Ok(p) if ends_in_write(p) => Kind::Write, _ => Kind::Read },
        "find" | "count" | "distinct" | "listindexes" | "listcollections" | "listdatabases" | "collstats" | "dbstats" | "serverstatus" | "buildinfo" | "ping" | "hello" | "ismaster"
            | "connectionstatus" | "hostinfo" | "explain" => Kind::Read,
        "insert" | "update" | "delete" | "findandmodify" => Kind::Write,
        _ => Kind::Schema,
    }
}
/// What a mongosh statement does: Read (find, aggregate without $out/$merge, counts, show, a known read runCommand),
/// Write (insert…, update…, delete…, findOneAnd…, $out/$merge), Schema (indexes, drop, create, other commands).
/// `verb` is the method's name; `no_where` for updateMany / deleteMany with an empty filter.
pub fn classify(text: &str) -> Statement {
    let t = text.trim().to_string();
    let st = match parse_stmt(text) { Ok(s) => s, Err(_) => return Statement { text: t, kind: Kind::Write, verb: String::new(), no_where: false } };
    if let Stmt::Use(_) = st { return Statement { text: t, kind: Kind::Other, verb: "use".into(), no_where: false } }
    let method = match &st { Stmt::Db { calls, .. } => calls.iter().find(|c| c.name != "explain").map(|c| c.name.clone()).unwrap_or_default(), _ => "show".into() };
    match plan(&st, 100, None) {
        Ok(p) => {
            let no_where = match p.cmd.keys().next().map(String::as_str) {
                Some("update") => p.cmd.get_array("updates").ok().and_then(|u| u.first()?.as_document().cloned()).is_some_and(|s| s.get_bool("multi").unwrap_or(false) && s.get_document("q").is_ok_and(|q| q.is_empty())),
                Some("delete") => p.cmd.get_array("deletes").ok().and_then(|u| u.first()?.as_document().cloned()).is_some_and(|s| s.get_i32("limit").unwrap_or(1) == 0 && s.get_document("q").is_ok_and(|q| q.is_empty())),
                _ => false,
            };
            Statement { text: t, kind: command_kind(&p.cmd), verb: p.verb, no_where }
        }
        // a statement Tern cannot run: asked first
        Err(_) => Statement { text: t, kind: Kind::Write, verb: method, no_where: false },
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// documents as rows

/// The readable name of a BSON value's type.
fn type_name(b: &Bson) -> &'static str {
    match b {
        Bson::Double(_) => "double", Bson::String(_) => "string", Bson::Document(_) => "object", Bson::Array(_) => "array", Bson::ObjectId(_) => "objectId", Bson::Boolean(_) => "bool",
        Bson::DateTime(_) => "date", Bson::Null | Bson::Undefined => "null", Bson::RegularExpression(_) => "regex", Bson::Int32(_) => "int", Bson::Int64(_) => "long", Bson::Timestamp(_) => "timestamp",
        Bson::Decimal128(_) => "decimal", Bson::Binary(b) if b.subtype == bson::spec::BinarySubtype::Uuid => "uuid", Bson::Binary(_) => "binData", Bson::MinKey => "minKey", Bson::MaxKey => "maxKey",
        _ => "javascript",
    }
}
/// A value as a grid cell: text as is, numbers, dates in ISO 8601, an ObjectId's hex, objects and arrays as compact JSON.
pub fn cell(b: &Bson) -> Option<String> {
    Some(match b {
        Bson::Null | Bson::Undefined => return None,
        Bson::String(s) => s.clone(),
        Bson::Int32(n) => n.to_string(), Bson::Int64(n) => n.to_string(), Bson::Double(f) => f.to_string(), Bson::Decimal128(d) => d.to_string(),
        Bson::Boolean(x) => x.to_string(),
        Bson::DateTime(d) => d.try_to_rfc3339_string().unwrap_or_else(|_| d.timestamp_millis().to_string()),
        Bson::ObjectId(o) => o.to_hex(),
        Bson::Binary(x) if x.subtype == bson::spec::BinarySubtype::Uuid => x.to_uuid().map(|u| u.to_string()).unwrap_or_default(),
        Bson::RegularExpression(r) => format!("/{}/{}", r.pattern, r.options),
        b => b.clone().into_relaxed_extjson().to_string(),
    })
}
fn pretty(d: &Document) -> String { serde_json::to_string_pretty(&Bson::Document(d.clone()).into_relaxed_extjson()).unwrap_or_default() }
/// Documents as rows: `_id` first, then every top-level field in the order first seen; each column's type is the one
/// seen ("mixed" when several); each row's whole document as relaxed Extended JSON.
pub fn docs_rows(docs: &[Document], limit: usize) -> Rows {
    let more = docs.len() > limit;
    let docs = &docs[..docs.len().min(limit)];
    let mut names: Vec<String> = vec![];
    if docs.iter().any(|d| d.contains_key("_id")) { names.push("_id".into()); }
    for d in docs { for k in d.keys() { if !names.contains(k) { names.push(k.clone()); } } }
    let cols = names.iter().map(|n| {
        let mut seen: Vec<&str> = docs.iter().filter_map(|d| d.get(n)).map(type_name).filter(|t| *t != "null").collect();
        seen.sort(); seen.dedup();
        Col { name: n.clone(), ty: match seen.as_slice() { [] => "null".into(), [one] => one.to_string(), _ => "mixed".into() } }
    }).collect();
    Rows { cols, rows: docs.iter().map(|d| names.iter().map(|n| d.get(n).and_then(cell)).collect()).collect(), more, key_col: names.first().filter(|n| *n == "_id").map(|_| 0), docs: docs.iter().map(pretty).collect(), ..Default::default() }
}
fn one_row(cols: &[(&str, &str)], row: Vec<Option<String>>) -> Rows { Rows { cols: cols.iter().map(|(n, t)| Col { name: n.to_string(), ty: t.to_string() }).collect(), rows: vec![row], ..Default::default() } }
fn num(b: Option<&Bson>) -> i64 { match b { Some(Bson::Int32(n)) => *n as i64, Some(Bson::Int64(n)) => *n, Some(Bson::Double(f)) => *f as i64, _ => 0 } }
/// A write's errors (writeErrors, writeConcernError) as an Err.
fn write_errors(d: &Document) -> Result<(), String> {
    if let Ok(e) = d.get_array("writeErrors") { if let Some(Bson::Document(x)) = e.first() { return Err(friendly(x.get_str("errmsg").unwrap_or("The write failed"))) } }
    if let Ok(x) = d.get_document("writeConcernError") { return Err(friendly(x.get_str("errmsg").unwrap_or("The write was not confirmed"))) }
    Ok(())
}
/// The answer of a command (or a cursor's documents) as rows.
fn shape(out: &Out, answer: &Document, docs: &[Document], cap: usize) -> Result<Rows, String> {
    Ok(match out {
        Out::Cursor => docs_rows(docs, cap),
        Out::Doc => match answer.get_document("cursor").ok().and_then(|c| c.get_array("firstBatch").ok()) {
            Some(b) => docs_rows(&b.iter().filter_map(|x| x.as_document().cloned()).collect::<Vec<_>>(), cap),
            None => docs_rows(std::slice::from_ref(answer), cap),
        },
        Out::Count => { let n = if docs.is_empty() { num(answer.get("n")) } else { num(docs[0].get("n")) }; one_row(&[("count", "int")], vec![Some(n.to_string())]) }
        Out::Values => {
            let v = answer.get_array("values").cloned().unwrap_or_default();
            let mut t: Vec<&str> = v.iter().map(type_name).collect(); t.sort(); t.dedup();
            let mut r = Rows { cols: vec![Col { name: "value".into(), ty: if t.len() == 1 { t[0].into() } else { "mixed".into() } }], rows: v.iter().take(cap).map(|b| vec![cell(b)]).collect(), more: v.len() > cap, ..Default::default() };
            r.docs = vec![];
            r
        }
        Out::Inserted(ids) => {
            write_errors(answer)?;
            let n = num(answer.get("n")) as u64;
            Rows { cols: vec![Col { name: "insertedId".into(), ty: "string".into() }], rows: ids.iter().take(cap).map(|i| vec![Some(shell(i))]).collect(), affected: n, ..Default::default() }
        }
        Out::Updated => {
            write_errors(answer)?;
            let up = answer.get_array("upserted").cloned().unwrap_or_default();
            let id = up.first().and_then(|u| u.as_document()?.get("_id").map(shell));
            let mut r = one_row(&[("matchedCount", "int"), ("modifiedCount", "int"), ("upsertedId", "string")], vec![Some((num(answer.get("n")) - up.len() as i64).to_string()), Some(num(answer.get("nModified")).to_string()), id]);
            r.affected = (num(answer.get("nModified")) + up.len() as i64) as u64;
            r
        }
        Out::Deleted => { write_errors(answer)?; let n = num(answer.get("n")); let mut r = one_row(&[("deletedCount", "int")], vec![Some(n.to_string())]); r.affected = n as u64; r }
        Out::Modified => {
            let n = answer.get_document("lastErrorObject").map(|l| num(l.get("n"))).unwrap_or(0);
            let mut r = match answer.get("value") { Some(Bson::Document(d)) => docs_rows(std::slice::from_ref(d), cap), _ => one_row(&[("value", "string")], vec![None]) };
            r.affected = n as u64;
            r
        }
        Out::Names => {
            let mut n: Vec<String> = docs.iter().filter_map(|d| d.get_str("name").ok().map(str::to_string)).collect();
            n.sort();
            Rows { cols: vec![Col { name: "name".into(), ty: "string".into() }], more: n.len() > cap, rows: n.into_iter().take(cap).map(|x| vec![Some(x)]).collect(), ..Default::default() }
        }
        Out::Dbs => {
            let d = answer.get_array("databases").cloned().unwrap_or_default();
            let rows = d.iter().filter_map(|x| x.as_document()).map(|x| vec![x.get_str("name").ok().map(str::to_string), Some(num(x.get("sizeOnDisk")).to_string()), x.get_bool("empty").ok().map(|b| b.to_string())]).collect();
            Rows { cols: vec![Col { name: "name".into(), ty: "string".into() }, Col { name: "sizeOnDisk".into(), ty: "long".into() }, Col { name: "empty".into(), ty: "bool".into() }], rows, ..Default::default() }
        }
    })
}

// ---------------------------------------------------------------------------------------------------------------------
// records changed in the grid

/// The `_id` values a grid's key may stand for: `ObjectId("…")`, a bare 24-hex (an ObjectId, or the same text),
/// a number, a quoted string; else the text itself.
pub fn key_filter(k: &str) -> Document {
    let t = k.trim();
    let mut c: Vec<Bson> = vec![];
    if t.len() == 24 && t.chars().all(|x| x.is_ascii_hexdigit()) { if let Ok(o) = ObjectId::parse_str(t) { c.push(Bson::ObjectId(o)); } }
    else if let Ok(v) = parse_value(t) { if !matches!(v, Bson::Document(_) | Bson::Array(_)) { c.push(v); } }
    if !c.contains(&Bson::String(k.to_string())) { c.push(Bson::String(k.to_string())); }
    if c.len() == 1 { doc! {"_id": c.remove(0)} } else { doc! {"_id": {"$in": c}} }
}
/// A JSON value from the grid or Claude as BSON (Extended JSON understood: {"$oid": …}, {"$date": …}); a JSON text
/// that is not JSON is read in mongosh's syntax.
fn from_json(v: &serde_json::Value) -> Result<Bson, String> {
    match v {
        serde_json::Value::String(s) if s.trim_start().starts_with('{') => match serde_json::from_str::<serde_json::Value>(s) { Ok(j) => Bson::try_from(j).map_err(|e| e.to_string()), Err(_) => parse_value(s) },
        v => Bson::try_from(v.clone()).map_err(|e| e.to_string()),
    }
}
/// What a grid change does to a document.
#[derive(Debug, PartialEq)]
pub enum Edit { Update(Document), Replace(Document), Insert(Document), Delete }
pub fn edit(c: &Change) -> Result<Edit, String> {
    if c.op == "delete" { return if c.key.is_some() { Ok(Edit::Delete) } else { Err("Which document? (no _id given)".into()) } }
    if c.op != "save" { return Err(format!("Not a change MongoDB documents take: {}", c.op)) }
    let whole = match c.values.get("") { Some(v) => match from_json(v)? { Bson::Document(d) => Some(d), b => return Err(format!("A document is {{…}}, not {}", shell(&b))) }, None => None };
    if c.key.is_none() {
        let d = match whole { Some(d) => d, None => match from_json(&serde_json::Value::Object(c.values.clone()))? { Bson::Document(d) => d, _ => Document::new() } };
        return Ok(Edit::Insert(d))
    }
    if let Some(d) = whole { return Ok(Edit::Replace(d)) }
    let (mut set, mut unset) = (Document::new(), Document::new());
    for (k, v) in &c.values {
        if k == "_id" { return Err("The _id cannot be changed (copy the document instead)".into()) }
        if v.is_null() { unset.insert(k, ""); } else { set.insert(k, from_json(v)?); }
    }
    let mut u = Document::new();
    if !set.is_empty() { u.insert("$set", set); }
    if !unset.is_empty() { u.insert("$unset", unset); }
    if u.is_empty() { return Err("Nothing to change".into()) }
    Ok(Edit::Update(u))
}

// ---------------------------------------------------------------------------------------------------------------------
// the connection

/// MongoDB errors in plain words, with the server's own text kept.
pub fn friendly(m: &str) -> String {
    let l = m.to_lowercase();
    if l.contains("authentication failed") || l.contains("auth failed") || l.contains("bad auth") { return format!("The database refused the user or password. ({m})") }
    if l.contains("connection refused") || l.contains("os error 61") || l.contains("os error 111") { return "Nothing answered at that host and port (is the database running? is the port right?)".into() }
    if l.contains("maxtimemsexpired") || l.contains("exceeded time limit") || l.contains("operation exceeded") { return "Stopped: it ran longer than the time limit.".into() }
    if l.contains("server selection timeout") { return format!("No MongoDB server answered within {} s (is the address right? is the database running?) ({m})", LIMIT.as_secs()) }
    m.to_string()
}
fn err(e: mongodb::error::Error) -> String { friendly(&e.to_string()) }
fn is_auth(e: &mongodb::error::Error) -> bool { matches!(*e.kind, mongodb::error::ErrorKind::Authentication { .. }) || e.to_string().to_lowercase().contains("authentication failed") }

/// How to connect: `cfg.host` is a host name or a whole mongodb:// / mongodb+srv:// connection string; `host`/`port`
/// are where it is reached (an SSH tunnel's local end: then one server, directly). `source`: where the user is defined.
pub async fn options(cfg: &DbConn, host: &str, port: u16, pass: &str, source: Option<&str>) -> Result<ClientOptions, String> {
    let h = cfg.host.trim();
    let mut o = if h.starts_with("mongodb://") || h.starts_with("mongodb+srv://") {
        let tunneled = !host.is_empty() && host != h;
        if h.starts_with("mongodb+srv://") && tunneled { return Err("A mongodb+srv:// address cannot go through a tunnel (SSH or another machine): use the mongodb://host:port address of one of its servers".into()) }
        let mut o = ClientOptions::parse(h).await.map_err(|e| format!("That connection string does not work: {}", friendly(&e.to_string())))?;
        if tunneled { o.hosts = vec![ServerAddress::Tcp { host: host.to_string(), port: Some(port) }]; o.direct_connection = Some(true); o.repl_set_name = None; }
        match o.credential.as_mut() {
            Some(c) => { if c.username.is_some() && c.password.is_none() && !pass.is_empty() { c.password = Some(pass.to_string()); } }
            None if !cfg.user.trim().is_empty() => { o.credential = Some(Credential::builder().username(cfg.user.trim().to_string()).password(pass.to_string()).source(source.map(str::to_string)).build()); }
            None => {}
        }
        o
    } else {
        let mut o = ClientOptions::default();
        o.hosts = vec![ServerAddress::Tcp { host: host.to_string(), port: Some(port) }];
        // one address: that server itself (as mongosh does), not the replica set it may belong to
        o.direct_connection = Some(true);
        if !cfg.user.trim().is_empty() {
            let src = source.map(str::to_string).unwrap_or_else(|| if cfg.database.trim().is_empty() { "admin".into() } else { cfg.database.trim().to_string() });
            o.credential = Some(Credential::builder().username(cfg.user.trim().to_string()).password(pass.to_string()).source(src).build());
        }
        o
    };
    o.app_name = Some("Tern".into());
    o.server_selection_timeout = Some(LIMIT);
    o.connect_timeout = Some(LIMIT);
    Ok(o)
}

impl Mongo {
    pub async fn connect(cfg: &DbConn, host: &str, port: u16, pass: &str) -> Result<Mongo, String> {
        let home = cfg.database.trim().to_string();
        let db = cfg.schema.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| home.clone());
        let open = |o: ClientOptions| async move {
            let client = Client::with_options(o).map_err(|e| (false, err(e)))?;
            match tokio::time::timeout(LIMIT + Duration::from_secs(5), client.database("admin").run_command(doc! {"ping": 1})).await {
                Err(_) => Err((false, format!("No MongoDB server answered within {} s (is the address right? is the database running?)", LIMIT.as_secs()))),
                Ok(Err(e)) => Err((is_auth(&e), err(e))),
                Ok(Ok(_)) => Ok(client),
            }
        };
        let client = match open(options(cfg, host, port, pass, None).await?).await {
            Ok(c) => c,
            // the user is often defined in admin while the form names the database to open: try there too
            Err((true, e)) if !cfg.host.contains("://") && !home.is_empty() && home != "admin" => open(options(cfg, host, port, pass, Some("admin")).await?).await.map_err(|_| e)?,
            Err((_, e)) => return Err(e),
        };
        Ok(Mongo { client, db, home })
    }
    fn database(&self, p: &Plan) -> Result<mongodb::Database, String> {
        if p.admin { return Ok(self.client.database("admin")) }
        let d = p.db.as_deref().unwrap_or(&self.db);
        if d.is_empty() { return Err("Choose a database first: use <name>".into()) }
        Ok(self.client.database(d))
    }
    /// Run a plan: a cursor's documents (at most cap + 1), or the command's answer.
    async fn exec_plan(&mut self, p: &Plan) -> Result<Rows, String> {
        let t0 = Instant::now();
        let db = self.database(p)?;
        let (answer, docs) = if p.out == Out::Cursor || p.out == Out::Names || (p.out == Out::Count && p.cmd.contains_key("aggregate")) {
            let mut cur = db.run_cursor_command(p.cmd.clone()).await.map_err(err)?;
            let mut docs = vec![];
            while docs.len() <= p.cap { match cur.try_next().await.map_err(err)? { Some(d) => docs.push(d), None => break } }
            (Document::new(), docs)
        } else { (db.run_command(p.cmd.clone()).await.map_err(err)?, vec![]) };
        let mut r = shape(&p.out, &answer, &docs, p.cap)?;
        r.ms = t0.elapsed().as_millis() as u64;
        Ok(r)
    }
    async fn statement(&mut self, text: &str, limit: usize, timeout_s: u32, read_only: bool) -> Result<Rows, String> {
        let st = parse_stmt(text)?;
        if let Stmt::Use(d) = &st {
            if read_only { return Err("Not a read (use): it needs permission to change data".into()) }
            self.db = d.clone();
            return Ok(Rows { cols: vec![Col { name: "db".into(), ty: "string".into() }], rows: vec![vec![Some(d.clone())]], note: format!("switched to db {d}"), ..Default::default() })
        }
        let p = plan(&st, limit, (timeout_s > 0).then_some(timeout_s as i64 * 1000))?;
        if read_only && command_kind(&p.cmd) != Kind::Read { return Err(format!("Not a read ({}): it needs permission to change data", p.verb)) }
        if timeout_s > 0 { tokio::time::timeout(Duration::from_secs(timeout_s as u64 + 5), self.exec_plan(&p)).await.map_err(|_| "Stopped: it ran longer than the time limit.".to_string())? }
        else { self.exec_plan(&p).await }
    }

    /// Databases (admin, local and config left out); a user who may not list them sees the connection's own.
    pub async fn databases(&mut self) -> Result<Vec<String>, String> {
        match self.client.list_database_names().authorized_databases(true).await {
            Ok(mut n) => {
                n.retain(|d| !["admin", "local", "config"].contains(&d.as_str()));
                if !self.home.is_empty() && !n.contains(&self.home) { n.push(self.home.clone()); }
                n.sort();
                Ok(n)
            }
            Err(_) if !self.home.is_empty() => Ok(vec![self.home.clone()]),
            Err(e) => Err(err(e)),
        }
    }
    /// Collections, views and time series, each with its estimated count (views: none).
    pub async fn tables(&mut self, db: &str) -> Result<Vec<TableInfo>, String> {
        self.db = db.to_string();
        let d = self.client.database(db);
        // read as plain documents: a collection option this driver does not know never hides the list
        let specs: Vec<Document> = d.run_cursor_command(doc! {"listCollections": 1, "authorizedCollections": true}).await.map_err(err)?.try_collect().await.map_err(err)?;
        let mut out: Vec<TableInfo> = specs.iter().map(|s| TableInfo { name: s.get_str("name").unwrap_or_default().to_string(), kind: match s.get_str("type") { Ok("view") => "view", Ok("timeseries") => "timeseries", _ => "collection" }.into(), rows: None, comment: String::new() }).collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        let counts = futures::future::join_all(out.iter().map(|t| { let d = d.clone(); let (n, view) = (t.name.clone(), t.kind == "view"); async move { if view { None } else { d.collection::<Document>(&n).estimated_document_count().await.ok() } } })).await;
        for (t, n) in out.iter_mut().zip(counts) { t.rows = n; }
        Ok(out)
    }
    /// Fields seen in a sample of 200 documents (their types, whether some lack them), the indexes, and the
    /// collection's options with its indexes as JSON.
    pub async fn describe(&mut self, db: &str, table: &str) -> Result<Describe, String> {
        let d = self.client.database(db);
        let sample: Vec<Document> = d.run_cursor_command(doc! {"aggregate": table, "pipeline": [{"$sample": {"size": 200}}], "cursor": {}}).await.map_err(err)?.try_collect().await.map_err(err)?;
        let mut names: Vec<String> = vec![];
        for s in &sample { for k in s.keys() { if !names.contains(k) { names.push(k.clone()); } } }
        if let Some(i) = names.iter().position(|n| n == "_id") { let id = names.remove(i); names.insert(0, id); }
        let columns = names.iter().map(|n| {
            let mut t: Vec<&str> = sample.iter().filter_map(|s| s.get(n)).map(type_name).filter(|t| *t != "null").collect();
            t.sort(); t.dedup();
            let nullable = sample.iter().any(|s| matches!(s.get(n), None | Some(Bson::Null)));
            Column { name: n.clone(), ty: t.join("|"), nullable, key: if n == "_id" { "PRI".into() } else { String::new() }, default: None, extra: String::new(), comment: String::new() }
        }).collect();
        let idx: Vec<Document> = match d.run_cursor_command(doc! {"listIndexes": table}).await { Ok(c) => c.try_collect().await.unwrap_or_default(), Err(_) => vec![] };
        let indexes = idx.iter().map(|i| Index { name: i.get_str("name").unwrap_or_default().to_string(),
            columns: i.get_document("key").map(|k| k.iter().map(|(f, v)| match v { Bson::Int32(1) | Bson::Int64(1) | Bson::Double(1.0) => f.clone(), v => format!("{f} {}", cell(v).unwrap_or_default()) }).collect()).unwrap_or_default(),
            unique: i.get_bool("unique").unwrap_or(false) || i.get_str("name") == Ok("_id_") }).collect();
        let info: Vec<Document> = match d.run_cursor_command(doc! {"listCollections": 1, "filter": {"name": table}}).await { Ok(c) => c.try_collect().await.unwrap_or_default(), Err(_) => vec![] };
        let opts = info.first().and_then(|i| i.get_document("options").ok().cloned()).unwrap_or_default();
        let ddl = pretty(&doc! {"options": opts, "indexes": idx.into_iter().map(Bson::Document).collect::<Vec<_>>()});
        Ok(Describe { columns, indexes, fks: vec![], ddl })
    }
    pub async fn routines(&mut self, _db: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![]) }
    /// One mongosh statement in the console's database.
    pub async fn run(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> { self.statement(sql, limit, timeout_s, false).await }
    /// Claude's reads: only a statement that reads (find, aggregate without $out/$merge, counts…), with the server's time limit.
    pub async fn read(&mut self, sql: &str, limit: usize, timeout_s: u32) -> Result<Rows, String> {
        let st = classify(sql);
        if st.kind != Kind::Read { parse_stmt(sql)?; return Err(format!("Not a read ({}): it needs permission to change data", if st.verb.is_empty() { "?" } else { &st.verb })) }
        self.statement(sql, limit, if timeout_s == 0 { 30 } else { timeout_s }, true).await
    }
    /// A page of a collection: `filter` is the query bar's filter in mongosh's syntax (empty: every document).
    pub async fn page(&mut self, db: &str, table: &str, filter: &str, order: Option<(&str, bool)>, offset: u64, limit: usize) -> Result<Rows, String> {
        self.db = db.to_string();
        let mut f = doc! {"find": table, "filter": parse_filter(filter)?, "skip": offset as i64, "limit": limit as i64 + 1, "batchSize": limit as i64 + 1, "maxTimeMS": PAGE_MS};
        if let Some((c, desc)) = order { f.insert("sort", doc! {c: if desc { -1 } else { 1 }}); }
        let p = Plan { admin: false, db: Some(db.to_string()), cmd: f, out: Out::Cursor, cap: limit, verb: "find".into() };
        self.exec_plan(&p).await
    }
    pub async fn count(&mut self, db: &str, table: &str, filter: &str) -> Result<u64, String> {
        let f = parse_filter(filter)?;
        let c = self.client.database(db).collection::<Document>(table);
        // a view has no estimated count: it is counted
        if f.is_empty() { if let Ok(n) = c.estimated_document_count().await { return Ok(n) } }
        c.count_documents(f).max_time(Duration::from_millis(PAGE_MS as u64)).await.map_err(err)
    }
    /// The documents an update or delete would touch (counted before it runs, for the approval card).
    pub async fn rows_touched(&mut self, sql: &str) -> Option<u64> {
        let p = plan(&parse_stmt(sql).ok()?, 1, None).ok()?;
        let (coll, (q, one)) = match p.cmd.keys().next()?.as_str() {
            "update" => (p.cmd.get_str("update").ok()?, p.cmd.get_array("updates").ok()?.first()?.as_document().map(|s| (s.get_document("q").cloned().unwrap_or_default(), !s.get_bool("multi").unwrap_or(false)))?),
            "delete" => (p.cmd.get_str("delete").ok()?, p.cmd.get_array("deletes").ok()?.first()?.as_document().map(|s| (s.get_document("q").cloned().unwrap_or_default(), s.get_i32("limit").unwrap_or(0) == 1))?),
            "findAndModify" => (p.cmd.get_str("findAndModify").ok()?, (p.cmd.get_document("query").cloned().unwrap_or_default(), true)),
            _ => return None,
        };
        let d = p.db.as_deref().unwrap_or(&self.db);
        if d.is_empty() { return None }
        let n = self.client.database(d).collection::<Document>(coll).count_documents(q).max_time(Duration::from_millis(PAGE_MS as u64)).await.ok()?;
        Some(if one { n.min(1) } else { n })
    }
    pub async fn exec(&mut self, sql: &str) -> Result<(), String> { self.run(sql, 1, 0).await.map(|_| ()) }
    /// The plan of a find or aggregate (queryPlanner), as pretty JSON.
    pub async fn explain(&mut self, sql: &str) -> Result<String, String> {
        let mut st = parse_stmt(sql)?;
        if let Stmt::Db { calls, .. } = &mut st { if !calls.iter().any(|c| c.name == "explain") { calls.push(Call { name: "explain".into(), args: vec![] }); } }
        let p = plan(&st, 100, None).map_err(|e| if e.contains("no plan") { "Only find, aggregate, count, distinct, update and delete have a plan.".into() } else { e })?;
        let a = self.database(&p)?.run_command(p.cmd.clone()).await.map_err(err)?;
        Ok(pretty(&a))
    }
    /// A document changed from the grid or by Claude: fields set ($set; null: $unset), the whole document replaced
    /// (under ""), a new one inserted (no key), or deleted. The key is the `_id` as the grid shows it.
    pub async fn change(&mut self, db: &str, table: &str, c: &Change) -> Result<u64, String> {
        let coll = self.client.database(db).collection::<Document>(table);
        let filter = || key_filter(c.key.as_deref().unwrap_or_default());
        match edit(c)? {
            Edit::Insert(d) => { coll.insert_one(d).await.map_err(err)?; Ok(1) }
            Edit::Update(u) => Ok(coll.update_one(filter(), u).await.map_err(err)?.matched_count),
            Edit::Replace(mut d) => {
                // the _id stays the record's own (the replacement may leave it out)
                if d.get("_id").is_some_and(|i| cell(i).as_deref() != c.key.as_deref().map(str::trim) && shell(i) != c.key.as_deref().unwrap_or_default().trim()) { return Err("The _id cannot be changed (copy the document instead)".into()) }
                d.remove("_id");
                Ok(coll.replace_one(filter(), d).await.map_err(err)?.matched_count)
            }
            Edit::Delete => Ok(coll.delete_one(filter()).await.map_err(err)?.deleted_count),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn calls(s: &str) -> (Option<String>, Option<String>, Vec<Call>) { match parse_stmt(s).unwrap() { Stmt::Db { db, coll, calls } => (db, coll, calls), o => panic!("{o:?}") } }

    #[test]
    fn mongosh_values() {
        let v = parse_value(r#"{ a: 1, 'b': "two", c: 2.5, d: -3, big: 9007199254740993, e: true, f: null, g: [1, 'x', ], // comment
            /* block */ h: ObjectId("64b7f0c2a1b2c3d4e5f60718"), i: ISODate("2024-05-01T10:00:00Z"), j: new Date("2024-05-01"), k: new Date(0),
            l: NumberLong(42), m: NumberInt("7"), n: NumberDecimal("1.10"), o: UUID("123e4567-e89b-12d3-a456-426614174000"), p: /ab\/c/i, q: {$gt: 10}, "x.y": 'it\'s', r: Timestamp(5, 1), s: MinKey, }"#).unwrap();
        let d = v.as_document().unwrap();
        assert_eq!(d.get("a"), Some(&Bson::Int32(1)));
        assert_eq!(d.get("b"), Some(&Bson::String("two".into())));
        assert_eq!(d.get("c"), Some(&Bson::Double(2.5)));
        assert_eq!(d.get("d"), Some(&Bson::Int32(-3)));
        assert_eq!(d.get("big"), Some(&Bson::Int64(9007199254740993)));
        assert_eq!((d.get("e"), d.get("f")), (Some(&Bson::Boolean(true)), Some(&Bson::Null)));
        assert_eq!(d.get_array("g").unwrap().len(), 2, "a trailing comma is fine");
        assert_eq!(d.get_object_id("h").unwrap().to_hex(), "64b7f0c2a1b2c3d4e5f60718");
        assert_eq!(cell(d.get("i").unwrap()).unwrap(), "2024-05-01T10:00:00Z");
        assert_eq!(cell(d.get("j").unwrap()).unwrap(), "2024-05-01T00:00:00Z");
        assert_eq!(d.get_datetime("k").unwrap().timestamp_millis(), 0);
        assert_eq!(d.get("l"), Some(&Bson::Int64(42)));
        assert_eq!(d.get("m"), Some(&Bson::Int32(7)));
        assert_eq!(cell(d.get("n").unwrap()).unwrap(), "1.10");
        assert_eq!(type_name(d.get("o").unwrap()), "uuid");
        assert_eq!(cell(d.get("o").unwrap()).unwrap(), "123e4567-e89b-12d3-a456-426614174000");
        assert_eq!(d.get("p"), Some(&Bson::RegularExpression(bson::Regex { pattern: "ab/c".into(), options: "i".into() })));
        assert_eq!(d.get_document("q").unwrap().get("$gt"), Some(&Bson::Int32(10)));
        assert_eq!(d.get_str("x.y").unwrap(), "it's");
        assert_eq!(d.get("r"), Some(&Bson::Timestamp(bson::Timestamp { time: 5, increment: 1 })));
        assert_eq!(d.get("s"), Some(&Bson::MinKey));
        // errors say where
        assert_eq!(parse_value("{a: 1,\n  b 2}").unwrap_err(), "Expected : after the field name (line 2, column 5)");
        assert!(parse_value("{a: 'open}").unwrap_err().starts_with("A quote is not closed (line 1, column 5)"));
        assert!(parse_value("{a: ObjectId('xyz')}").unwrap_err().starts_with("Not an ObjectId: xyz"));
        assert!(parse_value("{a: foo}").unwrap_err().starts_with("Unknown name: foo"));
        assert_eq!(parse_filter("status: 'paid'").unwrap(), doc! {"status": "paid"});
        assert_eq!(parse_filter("").unwrap(), Document::new());
        // and back
        assert_eq!(shell(&Bson::ObjectId(ObjectId::parse_str("64b7f0c2a1b2c3d4e5f60718").unwrap())), r#"ObjectId("64b7f0c2a1b2c3d4e5f60718")"#);
        assert_eq!(shell(&Bson::Document(doc! {"a b": 1i64, "c": "x"})), r#"{"a b": NumberLong(1), c: "x"}"#);
    }

    #[test]
    fn statements_and_chains() {
        let (db, coll, c) = calls("db.orders.find({status: 'paid'}, {total: 1}).sort({total: -1}).limit(5);");
        assert_eq!((db, coll.as_deref()), (None, Some("orders")));
        assert_eq!(c.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), vec!["find", "sort", "limit"]);
        assert_eq!(calls("db.getCollection('my coll').countDocuments()").1.as_deref(), Some("my coll"));
        assert_eq!(calls("db['a-b'].find()").1.as_deref(), Some("a-b"));
        assert_eq!(calls("db.system.users.find()").1.as_deref(), Some("system.users"));
        assert_eq!(calls("db.getSiblingDB('other').x.find()").0.as_deref(), Some("other"));
        let (_, coll, c) = calls("db.getCollectionNames()"); assert!(coll.is_none() && c[0].name == "getCollectionNames");
        assert_eq!(parse_stmt("show dbs").unwrap(), Stmt::ShowDbs);
        assert_eq!(parse_stmt("show collections;").unwrap(), Stmt::ShowCollections);
        assert_eq!(parse_stmt("use shop").unwrap(), Stmt::Use("shop".into()));
        assert!(parse_stmt("db.orders").unwrap_err().contains("db.orders.find()"));
        assert!(parse_stmt("db.orders.find({}) extra").unwrap_err().starts_with("Unexpected text (line 1, column 20)"));
        assert!(parse_stmt("select * from x").is_err());

        // the commands they become
        let p = plan(&parse_stmt("db.orders.find({status: 'paid'}).sort({total: -1}).skip(10).limit(5)").unwrap(), 100, Some(2000)).unwrap();
        assert_eq!(p.cmd, doc! {"find": "orders", "filter": {"status": "paid"}, "sort": {"total": -1}, "skip": 10i64, "limit": 5i64, "batchSize": 5i64, "maxTimeMS": 2000i64});
        let p = plan(&parse_stmt("db.orders.find()").unwrap(), 100, None).unwrap();
        assert_eq!(p.cmd.get_i64("limit"), Ok(101), "a find without limit reads one more than is shown");
        let p = plan(&parse_stmt("db.o.updateMany({}, {$set: {a: 1}}, {upsert: true})").unwrap(), 100, None).unwrap();
        assert_eq!(p.cmd, doc! {"update": "o", "updates": [{"q": {}, "u": {"$set": {"a": 1}}, "multi": true, "upsert": true}]});
        assert!(plan(&parse_stmt("db.o.updateOne({}, {a: 1})").unwrap(), 100, None).unwrap_err().contains("operators"));
        assert!(plan(&parse_stmt("db.o.replaceOne({}, {$set: {a: 1}})").unwrap(), 100, None).unwrap_err().contains("replacement"));
        let p = plan(&parse_stmt("db.o.insertOne({a: 1})").unwrap(), 100, None).unwrap();
        let docs = p.cmd.get_array("documents").unwrap();
        assert!(docs[0].as_document().unwrap().get_object_id("_id").is_ok(), "an _id is given before sending");
        assert!(matches!(&p.out, Out::Inserted(ids) if ids.len() == 1));
        let p = plan(&parse_stmt("db.o.deleteOne({a: 1})").unwrap(), 100, None).unwrap();
        assert_eq!(p.cmd, doc! {"delete": "o", "deletes": [{"q": {"a": 1}, "limit": 1}]});
        let p = plan(&parse_stmt("db.o.createIndex({a: 1, b: -1}, {unique: true})").unwrap(), 100, None).unwrap();
        assert_eq!(p.cmd, doc! {"createIndexes": "o", "indexes": [{"key": {"a": 1, "b": -1}, "name": "a_1_b_-1", "unique": true}]});
        let p = plan(&parse_stmt("db.o.find({a: 1}).explain('executionStats')").unwrap(), 100, None).unwrap();
        assert_eq!(p.cmd.get_str("verbosity"), Ok("executionStats"));
        assert_eq!(p.cmd.get_document("explain").unwrap().get_str("find"), Ok("o"));
        assert!(plan(&parse_stmt("db.o.find().foo()").unwrap(), 100, None).is_err());
        let p = plan(&parse_stmt("db.runCommand({ping: 1})").unwrap(), 100, None).unwrap(); assert_eq!(p.cmd, doc! {"ping": 1});
    }

    #[test]
    fn what_statements_do() {
        let k = |s: &str| classify(s).kind;
        for r in ["db.o.find({})", "db.o.findOne()", "db.o.countDocuments({a: 1})", "db.o.estimatedDocumentCount()", "db.o.distinct('a')", "db.o.aggregate([{$match: {}}])",
            "db.o.getIndexes()", "db.o.stats()", "db.o.find().explain()", "db.getCollectionNames()", "show dbs", "show collections", "db.runCommand({ping: 1})", "db.runCommand({serverStatus: 1})", "db.stats()"] {
            assert_eq!(k(r), Kind::Read, "{r}");
        }
        for w in ["db.o.insertOne({a: 1})", "db.o.insertMany([{a: 1}])", "db.o.updateOne({a: 1}, {$set: {b: 2}})", "db.o.replaceOne({a: 1}, {b: 2})", "db.o.deleteMany({a: 1})",
            "db.o.findOneAndUpdate({a: 1}, {$set: {b: 1}})", "db.o.findOneAndDelete({a: 1})", "db.o.aggregate([{$match: {}}, {$out: 'x'}])", "db.o.aggregate([{$merge: {into: 'x'}}])",
            "db.o.bulkWrite([])", "this is not mongosh"] {
            assert_eq!(k(w), Kind::Write, "{w}");
        }
        for s in ["db.o.createIndex({a: 1})", "db.o.dropIndex('a_1')", "db.o.drop()", "db.createCollection('x')", "db.dropDatabase()", "db.o.renameCollection('p')", "db.runCommand({collMod: 'o'})"] {
            assert_eq!(k(s), Kind::Schema, "{s}");
        }
        assert_eq!(k("use other"), Kind::Other);
        assert_eq!(classify("db.o.updateMany({}, {$set: {a: 1}})").verb, "updateMany");
        assert!(classify("db.o.updateMany({}, {$set: {a: 1}})").no_where);
        assert!(classify("db.o.deleteMany({})").no_where);
        assert!(!classify("db.o.deleteMany({a: 1})").no_where);
        assert!(!classify("db.o.deleteOne({})").no_where);
    }

    #[test]
    fn documents_as_rows() {
        let id = ObjectId::parse_str("64b7f0c2a1b2c3d4e5f60718").unwrap();
        let docs = vec![
            doc! {"name": "Ada", "_id": id, "age": 36, "at": bson::DateTime::from_millis(0), "tags": ["a", "b"], "addr": {"city": "Paris"}},
            doc! {"_id": 2, "name": "Bob", "age": 4.5, "extra": true, "none": Bson::Null},
            doc! {"_id": "x", "name": "Cy"},
        ];
        let r = docs_rows(&docs, 2);
        assert_eq!(r.cols.iter().map(|c| (c.name.as_str(), c.ty.as_str())).collect::<Vec<_>>(),
            vec![("_id", "mixed"), ("name", "string"), ("age", "mixed"), ("at", "date"), ("tags", "array"), ("addr", "object"), ("extra", "bool"), ("none", "null")]);
        assert_eq!(r.rows[0], vec![Some("64b7f0c2a1b2c3d4e5f60718".into()), Some("Ada".into()), Some("36".into()), Some("1970-01-01T00:00:00Z".into()), Some(r#"["a","b"]"#.into()), Some(r#"{"city":"Paris"}"#.into()), None, None]);
        assert_eq!(r.rows[1][0].as_deref(), Some("2"));
        assert_eq!((r.key_col, r.more, r.docs.len()), (Some(0), true, 2));
        assert!(r.docs[0].contains("\"$oid\": \"64b7f0c2a1b2c3d4e5f60718\"") && r.docs[0].contains("\n  \"name\": \"Ada\""), "{}", r.docs[0]);
        // a write's answer
        let up = shape(&Out::Updated, &doc! {"n": 2, "nModified": 1, "ok": 1.0}, &[], 10).unwrap();
        assert_eq!((up.affected, up.rows[0][0].as_deref()), (1, Some("2")));
        assert!(shape(&Out::Deleted, &doc! {"n": 0, "writeErrors": [{"errmsg": "boom"}]}, &[], 10).unwrap_err().contains("boom"));
        assert_eq!(shape(&Out::Count, &Document::new(), &[doc! {"_id": 1, "n": 7}], 10).unwrap().rows[0][0].as_deref(), Some("7"));
    }

    #[test]
    fn grid_changes() {
        let ch = |op: &str, key: Option<&str>, v: serde_json::Value| Change { op: op.into(), key: key.map(str::to_string), values: v.as_object().unwrap().clone() };
        let id = ObjectId::parse_str("64b7f0c2a1b2c3d4e5f60718").unwrap();
        assert_eq!(key_filter("64b7f0c2a1b2c3d4e5f60718"), doc! {"_id": {"$in": [id, "64b7f0c2a1b2c3d4e5f60718"]}});
        assert_eq!(key_filter(r#"ObjectId("64b7f0c2a1b2c3d4e5f60718")"#), doc! {"_id": {"$in": [id, r#"ObjectId("64b7f0c2a1b2c3d4e5f60718")"#]}});
        assert_eq!(key_filter("42"), doc! {"_id": {"$in": [42, "42"]}});
        assert_eq!(key_filter("'abc'"), doc! {"_id": {"$in": ["abc", "'abc'"]}});
        assert_eq!(key_filter("plain"), doc! {"_id": "plain"});
        assert_eq!(edit(&ch("save", Some("1"), json!({"name": "Ada", "age": null, "at": {"$date": "2024-05-01T00:00:00Z"}}))).unwrap(),
            Edit::Update(doc! {"$set": {"name": "Ada", "at": bson::DateTime::parse_rfc3339_str("2024-05-01T00:00:00Z").unwrap()}, "$unset": {"age": ""}}));
        assert_eq!(edit(&ch("save", Some("1"), json!({"": "{\"_id\": 1, \"a\": 2}"}))).unwrap(), Edit::Replace(doc! {"_id": 1, "a": 2}));
        assert_eq!(edit(&ch("save", Some("1"), json!({"": "{_id: 1, at: ISODate('2024-05-01')}"}))).unwrap(), Edit::Replace(doc! {"_id": 1, "at": bson::DateTime::parse_rfc3339_str("2024-05-01T00:00:00Z").unwrap()}));
        assert_eq!(edit(&ch("save", None, json!({"a": 1}))).unwrap(), Edit::Insert(doc! {"a": 1}));
        assert_eq!(edit(&ch("delete", Some("1"), json!({}))).unwrap(), Edit::Delete);
        assert!(edit(&ch("save", Some("1"), json!({"_id": 5}))).is_err());
    }

    #[tokio::test]
    async fn connection_strings_and_tunnels() {
        let c = |host: &str, user: &str, db: &str| -> DbConn { serde_json::from_value(json!({"id": "m", "name": "docs", "engine": "mongodb", "host": host, "user": user, "database": db})).unwrap() };
        let o = options(&c("db.example.com", "app", "shop"), "db.example.com", 27017, "pw", None).await.unwrap();
        assert_eq!((o.direct_connection, o.app_name.as_deref()), (Some(true), Some("Tern")));
        let cr = o.credential.unwrap();
        assert_eq!((cr.username.as_deref(), cr.password.as_deref(), cr.source.as_deref()), (Some("app"), Some("pw"), Some("shop")));
        assert!(options(&c("localhost", "", ""), "localhost", 27017, "", None).await.unwrap().credential.is_none());
        let u = "mongodb://bob@a.example.com:27017,b.example.com:27017/shop?replicaSet=rs0&authSource=admin";
        let o = options(&c(u, "", ""), u, 27017, "pw", None).await.unwrap();
        assert_eq!(o.credential.as_ref().unwrap().password.as_deref(), Some("pw"), "the password goes in where the string has none");
        assert_eq!(o.hosts.len(), 2);
        let o = options(&c(u, "", ""), "127.0.0.1", 40001, "pw", None).await.unwrap();
        assert_eq!((o.hosts.clone(), o.direct_connection), (vec![ServerAddress::Tcp { host: "127.0.0.1".into(), port: Some(40001) }], Some(true)), "through a tunnel: its local end, directly");
        let srv = "mongodb+srv://bob@cluster0.example.net/";
        assert!(options(&c(srv, "", ""), "127.0.0.1", 40001, "pw", None).await.unwrap_err().contains("cannot go through a tunnel"));
    }

    fn live() -> Option<String> { std::env::var("TERN_MONGO_TEST").ok() }
    /// A real MongoDB (TERN_MONGO_TEST=<connection string>): browse, a page with a filter, the console, Claude's read,
    /// changes from the grid. Works in a database "tern_test" it drops at the end.
    #[tokio::test]
    #[ignore]
    async fn live_browse_run_and_change() {
        let Some(uri) = live() else { return };
        super::super::web::tls_default();
        let cfg: DbConn = serde_json::from_value(json!({"id": "m", "name": "live", "engine": "mongodb", "host": uri, "database": "tern_test"})).unwrap();
        let mut m = Mongo::connect(&cfg, &uri, 27017, "").await.unwrap();
        m.run("db.people.drop()", 10, 0).await.ok();
        let r = m.run("db.people.insertMany([{name: 'Ada', age: 36}, {name: 'Bob', age: 4}])", 10, 0).await.unwrap();
        assert_eq!(r.affected, 2);
        assert!(m.databases().await.unwrap().contains(&"tern_test".to_string()));
        assert!(m.tables("tern_test").await.unwrap().iter().any(|t| t.name == "people" && t.kind == "collection"));
        let p = m.page("tern_test", "people", "{age: {$gt: 10}}", Some(("name", false)), 0, 10).await.unwrap();
        assert_eq!((p.rows.len(), p.cols[0].name.as_str(), p.key_col), (1, "_id", Some(0)));
        let id = p.rows[0][0].clone().unwrap();
        assert_eq!(m.run("db.people.find().sort({name: 1})", 1, 0).await.unwrap().more, true);
        assert!(m.read("db.people.insertOne({x: 1})", 10, 0).await.unwrap_err().starts_with("Not a read (insertOne)"));
        assert_eq!(m.read("db.people.countDocuments({})", 10, 0).await.unwrap().rows[0][0].as_deref(), Some("2"));
        let ch = |op: &str, key: Option<&str>, v: serde_json::Value| Change { op: op.into(), key: key.map(str::to_string), values: v.as_object().unwrap().clone() };
        assert_eq!(m.change("tern_test", "people", &ch("save", Some(&id), json!({"age": 37}))).await, Ok(1));
        assert_eq!(m.run("db.people.findOne({name: 'Ada'})", 10, 0).await.unwrap().rows[0][2].as_deref(), Some("37"));
        assert_eq!(m.change("tern_test", "people", &ch("delete", Some(&id), json!({}))).await, Ok(1));
        assert_eq!(m.count("tern_test", "people", "").await.unwrap(), 1);
        assert!(m.explain("db.people.find({name: 'Bob'})").await.unwrap().contains("queryPlanner"));
        for (st, rows) in [("db.people.aggregate([{$group: {_id: null, n: {$sum: 1}}}])", 1), ("db.people.distinct('name')", 1), ("show dbs", 0), ("show collections", 1),
            ("db.people.createIndex({name: 1})", 1), ("db.people.getIndexes()", 2), ("db.people.updateMany({}, {$inc: {age: 1}})", 1), ("db.people.stats()", 1), ("db.getCollectionNames()", 1)] {
            let r = m.run(st, 10, 0).await.unwrap_or_else(|e| panic!("{st}: {e}"));
            assert!(r.rows.len() >= rows, "{st}: {r:?}");
        }
        let d = m.describe("tern_test", "people").await.unwrap();
        assert_eq!((d.columns[0].name.as_str(), d.columns[0].key.as_str(), d.indexes.len()), ("_id", "PRI", 2));
        assert!(d.ddl.contains("\"indexes\""));
        assert!(m.run("db.people.find().explain()", 10, 0).await.unwrap().cols.iter().any(|c| c.name == "queryPlanner"));
        m.run("db.dropDatabase()", 10, 0).await.unwrap();
        // the form's host, port and user (defined in admin, while the form names another database)
        if let Some(rest) = uri.strip_prefix("mongodb://").and_then(|r| r.split_once('@')) {
            let (user, pass) = rest.0.split_once(':').unwrap_or((rest.0, ""));
            let (host, port) = rest.1.split('/').next().unwrap().split_once(':').unwrap();
            let f: DbConn = serde_json::from_value(json!({"id": "m", "name": "live", "engine": "mongodb", "host": host, "user": user, "database": "tern_test"})).unwrap();
            assert!(Mongo::connect(&f, host, port.parse().unwrap(), pass).await.is_ok());
            let e = Mongo::connect(&f, host, port.parse().unwrap(), "wrong").await.err().unwrap();
            assert!(e.starts_with("The database refused the user or password"), "{e}");
            assert!(!e.contains("wrong"));
        }
    }
}
