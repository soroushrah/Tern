//! What a SQL statement does, before it runs: read, write, schema change, transaction control, or several statements
//! hidden in one. Tern uses it for its safety rules (permissions per connection, approvals, the no-WHERE guard, the
//! MariaDB/MySQL implicit commit warning) for you and for Claude alike. Comments and quoted text are ignored.
use super::config::Engine;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// SELECT, SHOW, DESCRIBE, EXPLAIN, WITH … SELECT: reads only
    Read,
    /// INSERT, UPDATE, DELETE, REPLACE, MERGE, LOAD DATA, CALL: changes data
    Write,
    /// CREATE, ALTER, DROP, TRUNCATE, RENAME, GRANT, REVOKE: changes the schema (MariaDB/MySQL commits it at once)
    Schema,
    /// BEGIN, START TRANSACTION, COMMIT, ROLLBACK, SAVEPOINT, SET autocommit
    Tx,
    /// SET, USE and others: neither reads tables nor changes them
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Statement { pub text: String, pub kind: Kind, pub verb: String, /** UPDATE/DELETE without WHERE */ pub no_where: bool }

/// An Oracle PL/SQL block (or a stored program) is being read: its inner `;` don't end it (a line with only `/` does).
fn in_block(cur: &str, dollar: bool) -> bool {
    if dollar { return false }
    let w = words(cur);
    match w.first().map(String::as_str) {
        Some("DECLARE") => true,
        Some("BEGIN") => !matches!(w.get(1).map(String::as_str), None | Some("TRANSACTION") | Some("WORK") | Some("TRAN")),
        Some("CREATE") => { let rest: Vec<&str> = w.iter().skip(1).map(String::as_str).filter(|x| !["OR", "REPLACE", "EDITIONABLE", "NONEDITIONABLE"].contains(x)).collect(); matches!(rest.first(), Some(&"PROCEDURE") | Some(&"FUNCTION") | Some(&"PACKAGE") | Some(&"TRIGGER") | Some(&"TYPE")) && rest.len() > 1 }
        _ => false,
    }
}

/// The statements of a script, split on `;` outside quotes and comments, each classified. PostgreSQL `$tag$ … $tag$`
/// bodies are quoted text; Oracle blocks (BEGIN … END; DECLARE …; CREATE PROCEDURE …) end at a line with only `/`.
pub fn split(sql: &str) -> Vec<Statement> {
    let mut out = vec![]; let mut cur = String::new(); let mut dollar = false;
    let b: Vec<char> = sql.chars().collect(); let mut i = 0;
    while i < b.len() {
        let c = b[i];
        // a line with only "/" (SQL*Plus) ends the statement
        if c == '/' && (i == 0 || b[i - 1] == '\n') && b[i + 1..].iter().take_while(|x| **x != '\n').all(|x| x.is_whitespace()) {
            let t = cur.trim().to_string(); if !t.is_empty() { out.push(classify(&t)); } cur.clear(); dollar = false;
            while i < b.len() && b[i] != '\n' { i += 1; } continue
        }
        match c {
            // PostgreSQL dollar quoting: $$ … $$ or $tag$ … $tag$
            '$' if { let mut j = i + 1; while j < b.len() && (b[j].is_alphanumeric() || b[j] == '_') { j += 1; } j < b.len() && b[j] == '$' && !(j > i + 1 && b[i + 1].is_ascii_digit()) } => {
                let mut j = i + 1; while b[j] != '$' { j += 1; }
                let tag: String = b[i..=j].iter().collect(); cur.push_str(&tag); i = j + 1; dollar = true;
                let tl: Vec<char> = tag.chars().collect();
                while i < b.len() { if b[i] == '$' && b[i..].starts_with(&tl) { cur.push_str(&tag); i += tl.len(); break } cur.push(b[i]); i += 1; }
                continue
            }
            '\'' | '"' | '`' => { let q = c; cur.push(c); i += 1; while i < b.len() { cur.push(b[i]); if b[i] == '\\' && i + 1 < b.len() { i += 1; cur.push(b[i]); } else if b[i] == q { if i + 1 < b.len() && b[i + 1] == q { i += 1; cur.push(b[i]); } else { break } } i += 1; } }
            '-' if i + 1 < b.len() && b[i + 1] == '-' => { while i < b.len() && b[i] != '\n' { i += 1; } cur.push(' '); continue }
            '#' => { while i < b.len() && b[i] != '\n' { i += 1; } cur.push(' '); continue }
            '/' if i + 1 < b.len() && b[i + 1] == '*' => { i += 2; while i + 1 < b.len() && !(b[i] == '*' && b[i + 1] == '/') { i += 1; } i += 2; cur.push(' '); continue }
            ';' if in_block(&cur, dollar) => cur.push(c),
            ';' => { let t = cur.trim().to_string(); if !t.is_empty() { out.push(classify(&t)); } cur.clear(); dollar = false; }
            _ => cur.push(c),
        }
        i += 1;
    }
    let t = cur.trim().to_string(); if !t.is_empty() { out.push(classify(&t)); }
    out
}

/// Words of a statement with quoted text removed (for looking at its keywords).
fn words(t: &str) -> Vec<String> {
    let mut s = String::new(); let mut q: Option<char> = None;
    for c in t.chars() { match q { Some(x) => { if c == x { q = None; } } None => { if c == '\'' || c == '"' || c == '`' { q = Some(c); s.push(' '); } else if c.is_alphanumeric() || c == '_' { s.push(c.to_ascii_uppercase()); } else { s.push(' '); } } } }
    s.split_whitespace().map(str::to_string).collect()
}

pub fn classify(t: &str) -> Statement {
    let w = words(t);
    let first = w.first().cloned().unwrap_or_default();
    // WITH … : the verb after the CTEs decides (a WITH can also UPDATE/DELETE in some databases)
    let verb = if first == "WITH" { w.iter().rev().find(|x| ["SELECT", "INSERT", "UPDATE", "DELETE", "REPLACE", "MERGE"].contains(&x.as_str())).cloned().unwrap_or("SELECT".into()) } else { first.clone() };
    let kind = match verb.as_str() {
        "SELECT" | "SHOW" | "DESCRIBE" | "DESC" | "EXPLAIN" | "VALUES" | "TABLE" | "HELP" => {
            // SELECT … INTO OUTFILE / FOR UPDATE: not a plain read
            if w.iter().any(|x| x == "OUTFILE" || x == "DUMPFILE") { Kind::Write } else if verb == "SELECT" && w.windows(2).any(|p| p[0] == "FOR" && p[1] == "UPDATE") { Kind::Write } else { Kind::Read }
        }
        "INSERT" | "UPDATE" | "DELETE" | "REPLACE" | "MERGE" | "LOAD" | "CALL" | "DO" | "HANDLER" | "UPSERT" | "COPY" => Kind::Write,
        "CREATE" | "ALTER" | "DROP" | "TRUNCATE" | "RENAME" | "GRANT" | "REVOKE" | "COMMENT" | "ANALYZE" | "OPTIMIZE" | "REPAIR" | "FLUSH" | "PURGE" | "INSTALL" | "UNINSTALL" => Kind::Schema,
        // an Oracle PL/SQL block can change anything; BEGIN alone (or BEGIN TRANSACTION / WORK) starts a transaction
        "BEGIN" if !matches!(w.get(1).map(String::as_str), None | Some("TRANSACTION") | Some("WORK") | Some("TRAN") | Some("ISOLATION") | Some("READ")) => Kind::Write,
        "DECLARE" => Kind::Write,
        "BEGIN" | "START" | "COMMIT" | "ROLLBACK" | "SAVEPOINT" | "RELEASE" | "XA" | "LOCK" | "UNLOCK" => Kind::Tx,
        "SET" if w.iter().any(|x| x == "AUTOCOMMIT" || x == "TRANSACTION") => Kind::Tx,
        _ => Kind::Other,
    };
    let no_where = (verb == "UPDATE" || verb == "DELETE") && !w.iter().any(|x| x == "WHERE");
    // (0.15.0) EXPLAIN ANALYZE runs the statement it explains (PostgreSQL, MySQL, DuckDB), ANALYZE anywhere in its
    // options (`EXPLAIN (FORMAT JSON, ANALYZE) …`): it is what that statement is (a change when that cannot be told)
    if verb == "EXPLAIN" {
        const STATEMENTS: [&str; 14] = ["SELECT", "WITH", "INSERT", "UPDATE", "DELETE", "MERGE", "REPLACE", "CREATE", "ALTER", "DROP", "VALUES", "TABLE", "FROM", "COPY"];
        let at = w.iter().skip(1).position(|x| STATEMENTS.contains(&x.as_str())).map(|i| i + 1);
        if w[1..at.unwrap_or(w.len())].iter().any(|x| x == "ANALYZE" || x == "ANALYSE") {
            let Some(i) = at else { return Statement { text: t.to_string(), kind: Kind::Write, verb, no_where } };
            let inner = classify(&w[i..].join(" "));
            return Statement { text: t.to_string(), kind: inner.kind, verb, no_where: inner.no_where }
        }
    }
    Statement { text: t.to_string(), kind, verb, no_where }
}

/// (0.15.0) DuckDB's statements. Its own reads are reads (FROM first, SUMMARIZE, PIVOT / UNPIVOT, DESCRIBE, SHOW);
/// what writes a file or loads code never is: COPY (to a file, or into a table) and EXPORT DATABASE change data;
/// ATTACH / DETACH (a new file, another database to write), INSTALL / LOAD / UPDATE EXTENSIONS (code), IMPORT
/// DATABASE, CHECKPOINT and VACUUM change the schema; SET, RESET, PRAGMA and USE stay settings (never a read, so
/// Claude's reads refuse them).
pub fn classify_duck(t: &str) -> Statement {
    let base = classify(t);
    let w = words(t);
    let second = w.get(1).map(String::as_str);
    let kind = match base.verb.as_str() {
        "FROM" | "SUMMARIZE" | "PIVOT" | "UNPIVOT" | "PIVOT_WIDER" | "PIVOT_LONGER" => Kind::Read,
        "COPY" | "EXPORT" => Kind::Write,
        "ATTACH" | "DETACH" | "INSTALL" | "UNINSTALL" | "LOAD" | "IMPORT" | "CHECKPOINT" | "FORCE" | "VACUUM" => Kind::Schema,
        "UPDATE" if second == Some("EXTENSIONS") => Kind::Schema,
        _ => base.kind,
    };
    let no_where = base.no_where && kind == Kind::Write;
    Statement { kind, no_where, ..base }
}

/// Can this run read-only (as Claude's reads do: one statement, a plain read)?
pub fn read_only_ok(sql: &str) -> Result<Statement, String> {
    let s = split(sql);
    match s.as_slice() {
        [] => Err("Nothing to run".into()),
        [one] if one.kind == Kind::Read => Ok(one.clone()),
        [one] => Err(format!("Not a read ({}): it needs permission to change data", one.verb)),
        _ => Err("One statement at a time".into()),
    }
}

/// (0.14.0) The statements of a console's text in this database's language: SQL split on `;`; Redis commands and
/// Tern's vector commands one per line; MongoDB's shell split on `;` (and on lines that start a new `db.` statement);
/// InfluxDB's line protocol is one statement (its points), else as SQL.
pub fn split_for(e: Engine, text: &str) -> Vec<Statement> {
    match e {
        Engine::Mssql => split_mssql(text),
        Engine::Duckdb => split(text).into_iter().map(|s| classify_duck(&s.text)).collect(),
        Engine::Redis | Engine::Valkey | Engine::Qdrant | Engine::Chroma | Engine::Weaviate | Engine::Milvus | Engine::Pinecone =>
            text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#') && !l.starts_with("//")).map(|l| classify_for(e, l)).collect(),
        Engine::Mongodb => split_js(text).into_iter().map(|s| classify_for(e, s.trim())).collect(),
        Engine::Influxdb if super::influx::classify(text).verb == "WRITE" => vec![classify_for(e, text.trim())],
        // InfluxDB's first lines that say how to read the rest (-- db: name, -- sql, -- influxql) go with every statement
        Engine::Influxdb => {
            let lead: Vec<&str> = text.lines().take_while(|l| { let t = l.trim().to_lowercase(); t.starts_with("-- db:") || t == "-- sql" || t == "-- influxql" }).collect();
            let head = if lead.is_empty() { String::new() } else { format!("{}\n", lead.join("\n")) };
            split(text).into_iter().map(|s| classify_for(e, &format!("{head}{}", s.text))).collect()
        }
        _ => split(text).into_iter().map(|s| if e.sql() { s } else { classify_for(e, &s.text) }).collect(),
    }
}
/// (review 0.14.0) mongosh text split as JavaScript: on `;` and on a new line that starts a statement (db., show,
/// use) outside brackets, strings, regular expressions (/a--b/, /#fff/) and comments (// and /* */), which stay in.
pub fn split_js(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect(); let mut out = vec![]; let mut cur = String::new();
    let (mut i, mut d) = (0usize, 0i32);
    let prev_sig = |cur: &str| cur.trim_end().chars().last();
    while i < c.len() {
        let x = c[i];
        match x {
            '\'' | '"' | '`' => { cur.push(x); i += 1; while i < c.len() { cur.push(c[i]); if c[i] == '\\' && i + 1 < c.len() { i += 1; cur.push(c[i]); } else if c[i] == x { break } i += 1; } i += 1; continue }
            '/' if c.get(i + 1) == Some(&'/') => { while i < c.len() && c[i] != '\n' { cur.push(c[i]); i += 1; } continue }
            '/' if c.get(i + 1) == Some(&'*') => { cur.push_str("/*"); i += 2; while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) { cur.push(c[i]); i += 1; } cur.push_str("*/"); i += 2; continue }
            // a regular expression where a value is expected
            '/' if prev_sig(&cur).is_none_or(|p| "(,:[=!&|?{};".contains(p)) => { cur.push(x); i += 1; let mut class = false; while i < c.len() && c[i] != '\n' { cur.push(c[i]); if c[i] == '\\' && i + 1 < c.len() { i += 1; cur.push(c[i]); } else if c[i] == '[' { class = true } else if c[i] == ']' { class = false } else if c[i] == '/' && !class { break } i += 1; } i += 1; continue }
            '(' | '{' | '[' => d += 1, ')' | '}' | ']' => d -= 1,
            ';' if d <= 0 => { if !cur.trim().is_empty() { out.push(std::mem::take(&mut cur)); } cur.clear(); i += 1; continue }
            '\n' if d <= 0 => { let rest: String = c[i + 1..].iter().take(6).collect::<String>(); let r = rest.trim_start(); if (r.starts_with("db.") || r.starts_with("db[") || r.starts_with("show ") || r.starts_with("use ")) && !cur.trim().is_empty() { out.push(std::mem::take(&mut cur)); i += 1; continue } }
            _ => {}
        }
        cur.push(x); i += 1;
    }
    if !cur.trim().is_empty() { out.push(cur); }
    out
}
/// (0.14.0, review) SQL Server runs `SELECT 1 COMMIT DELETE FROM t` as three statements (no `;` needed): its text is
/// judged by every keyword in it outside quotes, [names] and comments, the strongest kind winning; a transaction word
/// among others makes it the user's (Tx: refused to Claude, never a read).
pub fn classify_mssql(t: &str) -> Statement {
    // [names] are names: their words never count
    // comments out (split leaves a space for each), every statement of it together
    let t2 = split(t).into_iter().map(|s| s.text).collect::<Vec<_>>().join(" ; ");
    let mut s = String::new(); let mut depth = 0;
    for c in t2.chars() { match c { '[' => depth += 1, ']' if depth > 0 => depth -= 1, _ if depth > 0 => {} _ => s.push(c) } }
    let w = words(&s);
    let base = classify(t);
    let has = |list: &[&str]| w.iter().any(|x| list.contains(&x.as_str()));
    const SCHEMA: &[&str] = &["CREATE", "ALTER", "DROP", "TRUNCATE", "GRANT", "DENY", "REVOKE", "BACKUP", "RESTORE", "DBCC", "BULK", "RECONFIGURE", "SHUTDOWN", "KILL", "OPENROWSET", "OPENDATASOURCE"];
    const WRITE: &[&str] = &["INSERT", "UPDATE", "DELETE", "MERGE", "EXEC", "EXECUTE", "INTO", "WRITETEXT", "UPDATETEXT", "OPENQUERY", "SP_EXECUTESQL"];
    const TX: &[&str] = &["COMMIT", "ROLLBACK", "SAVE", "BEGIN"];
    let first = w.first().map(String::as_str).unwrap_or("");
    let kind = if base.kind == Kind::Tx && w.len() <= 3 { Kind::Tx }
        else if has(TX) && !(first == "BEGIN" && !matches!(w.get(1).map(String::as_str), Some("TRAN" | "TRANSACTION" | "DISTRIBUTED"))) && w.iter().filter(|x| TX.contains(&x.as_str())).count() > 0 && w.len() > 3 { Kind::Tx }
        else if has(SCHEMA) { Kind::Schema }
        else if has(WRITE) || matches!(first, "IF" | "WHILE" | "DECLARE" | "SET" | "BEGIN" | "GOTO" | "WAITFOR" | "USE") && base.kind != Kind::Tx { if has(&["SELECT"]) && !has(WRITE) && matches!(first, "IF" | "WHILE" | "DECLARE") { Kind::Write } else { Kind::Write } }
        else if matches!(first, "SELECT" | "WITH" | "EXPLAIN") || base.kind == Kind::Read { Kind::Read }
        else if base.kind == Kind::Other { Kind::Write } else { base.kind };
    Statement { kind, ..base }
}
/// SQL Server's batches: split on lines that are only GO, then on `;`.
fn split_mssql(text: &str) -> Vec<Statement> {
    let mut out = vec![]; let mut cur = String::new();
    for l in text.lines() { if l.trim().eq_ignore_ascii_case("go") { out.extend(split(&cur)); cur.clear(); } else { cur.push_str(l); cur.push('\n'); } }
    out.extend(split(&cur));
    out.into_iter().map(|s| classify_mssql(&s.text)).collect()
}
/// (0.14.0) What a statement does, in this database's language.
pub fn classify_for(e: Engine, text: &str) -> Statement {
    match e {
        Engine::Mssql => classify_mssql(text),
        Engine::Duckdb => classify_duck(text),
        Engine::Redis | Engine::Valkey => super::kv::classify(text),
        Engine::Mongodb => super::mongo::classify(text),
        Engine::Influxdb => super::influx::classify(text),
        Engine::Qdrant | Engine::Chroma | Engine::Weaviate | Engine::Milvus | Engine::Pinecone => super::vector::classify(text),
        _ => classify(text),
    }
}
/// (0.14.0) Claude's reads in any language: one statement, a read.
pub fn read_only_for(e: Engine, text: &str) -> Result<Statement, String> {
    let s = split_for(e, text);
    match s.as_slice() {
        [] => Err("Nothing to run".into()),
        [one] if one.kind == Kind::Read => Ok(one.clone()),
        [one] => Err(format!("Not a read ({}): it needs permission to change data", one.verb)),
        _ => Err("One statement at a time".into()),
    }
}
/// (0.14.0) The statement under the cursor in this database's language (a line for Redis and vector commands).
pub fn statement_at_for(e: Engine, text: &str, offset: usize) -> String {
    if e.sql() { return statement_at(text, offset) }
    let offset = offset.min(text.len());
    let offset = (0..=offset).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    match e {
        Engine::Redis | Engine::Valkey | Engine::Qdrant | Engine::Chroma | Engine::Weaviate | Engine::Milvus | Engine::Pinecone => {
            let s = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0); let e2 = text[offset..].find('\n').map(|i| offset + i).unwrap_or(text.len());
            let line = text[s..e2].trim();
            // the cursor on an empty line: the line above
            if line.is_empty() { return text[..s].lines().rev().map(str::trim).find(|l| !l.is_empty()).unwrap_or("").to_string() }
            line.to_string()
        }
        _ => {
            // the statement (of split_for) whose text holds the cursor's line
            let line_start = text[..offset].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let cur_line = text[line_start..].lines().next().unwrap_or("").trim().to_string();
            let all = split_for(e, text);
            if all.len() <= 1 { return all.into_iter().next().map(|s| s.text).unwrap_or_default() }
            let before = &text[..offset];
            let n_before = split_for(e, before).len().max(1);
            let pick = if cur_line.is_empty() { n_before - 1 } else { (n_before - 1).min(all.len() - 1) };
            all.get(pick).map(|s| s.text.clone()).unwrap_or_default()
        }
    }
}

#[cfg(test)]
mod tests {
    /// (0.15.0) DuckDB's own statements: its reads are reads; COPY TO, EXPORT DATABASE, ATTACH, INSTALL / LOAD are
    /// changes or worse, never a read for Claude; EXPLAIN ANALYZE is what it runs, in every database.
    #[test]
    fn duckdb_statements_are_judged_in_its_own_words() {
        use super::Engine;
        for (t, k) in [("FROM orders LIMIT 5", Kind::Read), ("SUMMARIZE orders", Kind::Read), ("PIVOT sales ON year USING sum(x)", Kind::Read), ("DESCRIBE orders", Kind::Read),
            ("SHOW TABLES", Kind::Read), ("SELECT * FROM 'sales.csv'", Kind::Read), ("SELECT * FROM read_parquet('a.parquet')", Kind::Read), ("WITH a AS (SELECT 1) FROM a", Kind::Read),
            ("COPY orders TO 'out.csv'", Kind::Write), ("COPY (SELECT 1) TO 'x.parquet' (FORMAT parquet)", Kind::Write), ("COPY orders FROM 'in.csv'", Kind::Write), ("EXPORT DATABASE 'dump'", Kind::Write),
            ("ATTACH 'other.duckdb' AS o", Kind::Schema), ("DETACH o", Kind::Schema), ("INSTALL httpfs", Kind::Schema), ("LOAD httpfs", Kind::Schema), ("FORCE INSTALL spatial", Kind::Schema),
            ("UPDATE EXTENSIONS", Kind::Schema), ("IMPORT DATABASE 'dump'", Kind::Schema), ("CHECKPOINT", Kind::Schema), ("VACUUM", Kind::Schema), ("CREATE SECRET (TYPE s3)", Kind::Schema),
            ("SET threads = 1", Kind::Other), ("PRAGMA enable_profiling", Kind::Other), ("DELETE FROM t", Kind::Write), ("BEGIN TRANSACTION", Kind::Tx)] {
            assert_eq!(classify_for(Engine::Duckdb, t).kind, k, "{t}");
        }
        assert!(!classify_for(Engine::Duckdb, "UPDATE EXTENSIONS").no_where, "not a table without WHERE");
        assert!(classify_for(Engine::Duckdb, "DELETE FROM t").no_where);
        for t in ["COPY orders TO 'out.csv'", "ATTACH 'x.duckdb'", "INSTALL httpfs", "LOAD httpfs", "EXPORT DATABASE 'd'", "SET threads = 1", "SELECT 1; COPY t TO 'x'"] {
            assert!(read_only_for(Engine::Duckdb, t).is_err(), "{t} is not a read");
        }
        assert!(read_only_for(Engine::Duckdb, "FROM orders").is_ok() && read_only_for(Engine::Duckdb, "SUMMARIZE orders").is_ok());
        // EXPLAIN ANALYZE runs what it explains: everywhere
        for e in [Engine::Postgres, Engine::Mysql, Engine::Duckdb] {
            assert_eq!(classify_for(e, "EXPLAIN ANALYZE DELETE FROM orders").kind, Kind::Write, "{e:?}");
            assert!(classify_for(e, "EXPLAIN ANALYZE DELETE FROM orders").no_where);
            assert_eq!(classify_for(e, "EXPLAIN (ANALYZE, BUFFERS) UPDATE t SET a = 1 WHERE id = 2").kind, Kind::Write, "{e:?}");
            assert_eq!(classify_for(e, "EXPLAIN (FORMAT JSON, ANALYZE) DELETE FROM t WHERE id = 1").kind, Kind::Write, "{e:?}");
            assert_eq!(classify_for(e, "EXPLAIN ANALYZE").kind, Kind::Write, "{e:?}");
            assert_eq!(classify_for(e, "EXPLAIN ANALYZE SELECT * FROM t").kind, Kind::Read);
            assert_eq!(classify_for(e, "EXPLAIN SELECT * FROM t").kind, Kind::Read);
            assert!(read_only_for(e, "EXPLAIN ANALYZE DELETE FROM orders").is_err());
        }
    }
    #[test]
    fn sql_server_text_is_judged_by_every_statement_in_it() {
        use super::Engine;
        for (t, k) in [("SELECT 1 COMMIT DELETE FROM orders", Kind::Tx), ("UPDATE t SET a = 1 WHERE id = 1 DROP TABLE x", Kind::Schema), ("SELECT 1\nUPDATE t SET a = 2", Kind::Write),
            ("EXEC dbo.purge", Kind::Write), ("IF EXISTS (SELECT 1 FROM t) DELETE FROM t", Kind::Write), ("SELECT * INTO copy FROM t", Kind::Write), ("SELECT [delete], [drop] FROM [update]", Kind::Read),
            ("SELECT 'DROP TABLE x' AS s", Kind::Read), ("WITH c AS (SELECT 1 AS n) SELECT n FROM c", Kind::Read), ("BEGIN TRANSACTION", Kind::Tx), ("COMMIT", Kind::Tx), ("SELECT 1 -- DELETE FROM t", Kind::Read)] {
            assert_eq!(classify_for(Engine::Mssql, t).kind, k, "{t}");
        }
        assert!(read_only_for(Engine::Mssql, "SELECT 1 COMMIT DELETE FROM orders").is_err());
        assert!(read_only_for(Engine::Mssql, "SELECT 1\nGO\nDELETE FROM t").is_err(), "GO splits batches");
        assert!(read_only_for(Engine::Mssql, "SELECT TOP 5 * FROM [dbo].[Orders] WHERE note = 'delete me'").is_ok());
    }

    #[test]
    fn mongosh_text_splits_as_javascript() {
        assert_eq!(split_js("db.c.find({name: /a--b/})\ndb.c.find({color: /#fff/}); db.c.countDocuments({x: 'a;b'})").len(), 3);
        assert_eq!(split_js("db.c.find({x: 1}) // a comment; still one\n").len(), 1);
        assert_eq!(split_js("db.c.insertOne({\n  a: 1,\n  b: 'db.x'\n})").len(), 1, "a new line inside brackets is not a new statement");
        assert!(split_js("db.c.find({name: /a--b/})")[0].contains("/a--b/"), "the regex is kept whole");
    }

    #[test]
    fn each_language_splits_and_classifies_its_own_way() {
        use super::Engine;
        let r = split_for(Engine::Redis, "GET a\n\nSET b 1\n# a comment\nFLUSHDB");
        assert_eq!(r.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![Kind::Read, Kind::Write, Kind::Schema]);
        let m = split_for(Engine::Mongodb, "db.a.find({x: 1})\ndb.a.insertOne({\n  y: 2\n})");
        assert_eq!(m.iter().map(|s| s.kind).collect::<Vec<_>>(), vec![Kind::Read, Kind::Write], "a new db. line starts a statement");
        let i = split_for(Engine::Influxdb, "-- db: metrics\n-- influxql\nSELECT * FROM cpu; SELECT * FROM mem");
        assert_eq!(i.len(), 2); assert!(i.iter().all(|s| s.text.starts_with("-- db: metrics\n-- influxql\n")), "{i:?}");
        assert_eq!(split_for(Engine::Influxdb, "cpu,host=a v=1\ncpu,host=b v=2").len(), 1, "points are one write");
        assert!(read_only_for(Engine::Redis, "SET a 1").is_err() && read_only_for(Engine::Redis, "GET a").is_ok());
        assert_eq!(statement_at_for(Engine::Redis, "GET a\nHGETALL h\n", 8), "HGETALL h");
        assert_eq!(statement_at_for(Engine::Qdrant, "collections\n\n", 13), "collections", "an empty line: the one above");
        assert!(read_only_for(Engine::Qdrant, "search docs {\"text\": \"x\"}").is_ok() && read_only_for(Engine::Qdrant, "drop docs").is_err());
    }

    use super::*;
    #[test]
    fn statements_are_split_and_classified() {
        let s = split("SELECT 1; -- a comment; with a semicolon\nUPDATE t SET a='x;y' WHERE id=1; /* ; */ DELETE FROM t; create table x (id int)");
        assert_eq!(s.iter().map(|x| x.kind).collect::<Vec<_>>(), vec![Kind::Read, Kind::Write, Kind::Write, Kind::Schema]);
        assert!(!s[1].no_where && s[2].no_where, "DELETE without WHERE is caught");
        assert_eq!(s[1].text, "UPDATE t SET a='x;y' WHERE id=1", "a ; inside quotes is not a split");
    }
    #[test]
    fn reads_are_only_plain_reads() {
        assert!(read_only_ok("select * from orders where note = 'drop table x'").is_ok(), "words in quotes do not count");
        assert!(read_only_ok("WITH t AS (SELECT 1) SELECT * FROM t").is_ok());
        assert!(read_only_ok("SELECT * FROM t; DROP TABLE t").is_err(), "stacked statements are refused");
        assert!(read_only_ok("SELECT * FROM t; COMMIT").is_err(), "a sneaked COMMIT is refused");
        assert!(read_only_ok("SELECT * FROM t FOR UPDATE").is_err(), "locks rows: not a plain read");
        assert!(read_only_ok("SELECT * INTO OUTFILE '/tmp/x' FROM t").is_err());
        assert!(read_only_ok("WITH t AS (SELECT 1) DELETE FROM x").is_err());
        assert_eq!(classify("SET autocommit = 0").kind, Kind::Tx);
        assert_eq!(classify("SHOW TABLES").kind, Kind::Read);
        assert_eq!(classify("TRUNCATE orders").kind, Kind::Schema);
        assert_eq!(classify("update t set a = 1").no_where, true);
        assert_eq!(classify("DELETE FROM t WHERE id IN (SELECT id FROM u)").no_where, false);
    }
}

/// The statement under the cursor (offset in bytes): the text between the `;` before and after it, quotes respected.
pub fn statement_at(sql: &str, offset: usize) -> String {
    let b = sql.as_bytes(); let mut start = 0; let mut i = 0; let mut q: Option<u8> = None;
    while i < b.len() {
        let c = b[i];
        match q {
            Some(x) => { if c == b'\\' { i += 1; } else if c == x { q = None; } }
            None => match c {
                b'\'' | b'"' | b'`' => q = Some(c),
                b'-' if i + 1 < b.len() && b[i + 1] == b'-' => { while i < b.len() && b[i] != b'\n' { i += 1; } continue }
                b'/' if i + 1 < b.len() && b[i + 1] == b'*' => { i += 2; while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') { i += 1; } i += 2; continue }
                b';' => { if offset <= i { return sql[start..i].trim().to_string() } start = i + 1; }
                _ => {}
            },
        }
        i += 1;
    }
    let tail = sql[start.min(sql.len())..].trim();
    // the cursor after the last ';' on an empty line: the statement before it
    if tail.is_empty() { let prev = &sql[..start.saturating_sub(1)]; return prev.rsplit(';').next().unwrap_or("").trim().to_string() }
    tail.to_string()
}

#[cfg(test)]
mod at_tests {
    #[test]
    fn the_statement_under_the_cursor() {
        let s = "SELECT 1;\nUPDATE t SET a = ';' WHERE id = 2;\nSELECT 3";
        assert_eq!(super::statement_at(s, 3), "SELECT 1");
        assert_eq!(super::statement_at(s, 15), "UPDATE t SET a = ';' WHERE id = 2");
        assert_eq!(super::statement_at(s, s.len()), "SELECT 3");
        assert_eq!(super::statement_at("SELECT 9;\n", 10), "SELECT 9", "after the last ; on an empty line");
    }
}

#[cfg(test)]
mod dialect_tests {
    use super::*;
    #[test]
    fn postgres_bodies_and_oracle_blocks_stay_whole() {
        let pg = "CREATE FUNCTION add1(i int) RETURNS int AS $$ BEGIN RETURN i + 1; END; $$ LANGUAGE plpgsql; SELECT add1(2);";
        let s = split(pg);
        assert_eq!(s.len(), 2, "{s:?}"); assert_eq!(s[1].verb, "SELECT");
        let tagged = split("DO $body$ BEGIN PERFORM 1; END $body$; SELECT 1");
        assert_eq!(tagged.len(), 2, "{tagged:?}");
        assert_eq!(split("SELECT $1, 'a;b'").len(), 1, "a $1 parameter is not a quote");
        let ora = "BEGIN\n  UPDATE t SET a = 1;\n  COMMIT;\nEND;\n/\nSELECT * FROM t";
        let s = split(ora);
        assert_eq!(s.len(), 2, "{s:?}"); assert_eq!((s[0].kind, s[1].kind), (Kind::Write, Kind::Read), "a PL/SQL block is a change");
        let proc = "CREATE OR REPLACE PROCEDURE p AS BEGIN NULL; END;\n/\nSELECT 1 FROM dual";
        assert_eq!(split(proc).len(), 2);
        assert_eq!(classify("BEGIN").kind, Kind::Tx); assert_eq!(classify("BEGIN TRANSACTION").kind, Kind::Tx);
        assert_eq!(split("SELECT 1; SELECT 2").len(), 2, "plain SQL still splits");
    }
}
