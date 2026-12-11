//! What a SQL statement does, before it runs: read, write, schema change, transaction control, or several statements
//! hidden in one. Tern uses it for its safety rules (permissions per connection, approvals, the no-WHERE guard, the
//! MariaDB/MySQL implicit commit warning) for you and for Claude alike. Comments and quoted text are ignored.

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
    Statement { text: t.to_string(), kind, verb, no_where }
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

#[cfg(test)]
mod tests {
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
