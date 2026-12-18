//! (0.14.0) SQL autocompletion for the database console, as DBeaver's SQL Assist and DataGrip's completion do it:
//! what the cursor is after decides what is offered (tables after FROM / JOIN / UPDATE / INTO…, a table's columns after
//! `alias.`, keywords, the engine's functions and the statement's columns elsewhere), with DataGrip's two extras (an
//! INSERT's column list, a JOIN's ON from the foreign keys). No window here: the console's provider (ui/dbcomplete.rs)
//! hands in what the tree already knows through `Catalog`, and loads in the background what `needs` says is missing.
use super::driver::{Column, ForeignKey, TableInfo};

/// The SQL a connection speaks (keywords, functions, how names are quoted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect { My, Pg, Ora, Mssql, Sqlite, Duck }

/// What a proposal is (shown on its row, as DataGrip's and DBeaver's icons say it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind { Schema, Table, View, Column, Function, Procedure, Keyword, Join, ColumnList }
impl ItemKind {
    pub fn word(self) -> &'static str {
        match self { ItemKind::Schema => "schema", ItemKind::Table => "table", ItemKind::View => "view", ItemKind::Column => "column", ItemKind::Function => "function",
            ItemKind::Procedure => "procedure", ItemKind::Keyword => "keyword", ItemKind::Join => "join", ItemKind::ColumnList => "columns" }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub kind: ItemKind,
    /// shown at the right: a column's type, the table it belongs to, a function's kind
    pub detail: String,
    /// the text put in place of what was typed (`start..cursor`)
    pub insert: String,
}

/// A table named in the statement: `schema.name alias`.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct TableRef { pub schema: Option<String>, pub name: String, pub alias: Option<String> }

/// What is missing to answer (the provider loads it, then asks again).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Need { Schemas, Tables(String), Columns(String, String), Routines(String) }

/// A table's columns and foreign keys, as far as completion needs them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TableCols { pub columns: Vec<Column>, pub fks: Vec<ForeignKey> }

/// What the connection's tree and caches know; None: not loaded yet.
pub trait Catalog {
    fn schemas(&self) -> Option<Vec<String>>;
    fn tables(&self, schema: &str) -> Option<Vec<TableInfo>>;
    fn columns(&self, schema: &str, table: &str) -> Option<TableCols>;
    /// the database's own functions and procedures: (name, "FUNCTION" | "PROCEDURE" | …)
    fn routines(&self, schema: &str) -> Option<Vec<(String, String)>>;
}

/// Where the cursor is, for completion.
#[derive(Clone, Debug, PartialEq)]
pub enum Want {
    /// inside a string or a comment: nothing
    Nothing,
    /// a table (or schema) is expected
    Tables,
    /// after `a.` or `a.b.`: the names before the dot
    Dotted(Vec<String>),
    /// the column list of `INSERT INTO t (`
    InsertColumns(TableRef),
    /// after `JOIN t ON`: t, and the tables named before it
    JoinOn(TableRef),
    /// keywords, functions, the statement's columns
    Any,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ctx {
    pub want: Want,
    /// what was typed of the name (without its opening quote)
    pub prefix: String,
    /// where the replaced text starts (bytes, in the whole text; its opening quote included)
    pub start: usize,
    /// the quote the name was opened with (`"`, `` ` `` or `[`)
    pub quote: Option<char>,
    /// the tables of the statement under the cursor
    pub tables: Vec<TableRef>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok { Word { text: String, quoted: bool }, Dot, Comma, Open, Close, Other }

/// The statement around `cursor` (bytes): its range, and whether the cursor is inside a string or a comment.
fn statement_range(text: &str, cursor: usize) -> (usize, usize, bool) {
    let b = text.as_bytes(); let cursor = cursor.min(b.len());
    let (mut start, mut i) = (0usize, 0usize);
    let mut inside = false;
    // a span [s, e) the cursor may be inside (e: just after its end, or the end of the text when it is not closed)
    let span = |s: usize, e: usize, inside: &mut bool| { if cursor > s && cursor < e.max(s + 1) || (cursor > s && e >= b.len() && cursor == b.len()) { *inside = true; } };
    while i < b.len() {
        let c = b[i];
        match c {
            b'\'' | b'"' | b'`' | b'[' => {
                let close = if c == b'[' { b']' } else { c };
                let s = i; i += 1;
                while i < b.len() { if b[i] == b'\\' && c == b'\'' { i += 2; continue } if b[i] == close { if i + 1 < b.len() && b[i + 1] == close && c != b'[' { i += 2; continue } break } i += 1; }
                let e = (i + 1).min(b.len()); let closed = i < b.len();
                // only a string literal counts (a quoted name is still completed)
                if c == b'\'' { if closed { if cursor > s && cursor < e { inside = true; } } else { span(s, b.len(), &mut inside); } }
                i = e; continue
            }
            b'-' if i + 1 < b.len() && b[i + 1] == b'-' => { let s = i; while i < b.len() && b[i] != b'\n' { i += 1; } if cursor > s && cursor <= i { inside = true; } continue }
            b'/' if i + 1 < b.len() && b[i + 1] == b'*' => { let s = i; i += 2; while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') { i += 1; } let closed = i + 1 < b.len(); let e = if closed { i + 2 } else { b.len() }; if cursor > s && (cursor < e || !closed) { inside = true; } i = e; continue }
            b';' => { if cursor <= i { return (start, i, inside) } start = i + 1; inside = false; }
            _ => {}
        }
        i += 1;
    }
    (start, b.len(), inside)
}

/// The tokens of `s` (strings and comments left out).
fn tokens(s: &str) -> Vec<Tok> {
    let c: Vec<char> = s.chars().collect(); let mut out = vec![]; let mut i = 0;
    while i < c.len() {
        let x = c[i];
        if x.is_whitespace() { i += 1; continue }
        if x.is_alphanumeric() || x == '_' || x == '$' || x == '@' || x == '#' {
            let st = i; while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '$' || c[i] == '@' || c[i] == '#') { i += 1; }
            out.push(Tok::Word { text: c[st..i].iter().collect(), quoted: false }); continue
        }
        match x {
            '"' | '`' | '[' => {
                let close = if x == '[' { ']' } else { x }; i += 1; let mut t = String::new();
                while i < c.len() { if c[i] == close { if i + 1 < c.len() && c[i + 1] == close && x != '[' { t.push(close); i += 2; continue } break } t.push(c[i]); i += 1; }
                i += 1; out.push(Tok::Word { text: t, quoted: true }); continue
            }
            '\'' => { i += 1; while i < c.len() { if c[i] == '\\' { i += 2; continue } if c[i] == '\'' { if i + 1 < c.len() && c[i + 1] == '\'' { i += 2; continue } break } i += 1; } i += 1; out.push(Tok::Other); continue }
            '-' if i + 1 < c.len() && c[i + 1] == '-' => { while i < c.len() && c[i] != '\n' { i += 1; } continue }
            '/' if i + 1 < c.len() && c[i + 1] == '*' => { i += 2; while i + 1 < c.len() && !(c[i] == '*' && c[i + 1] == '/') { i += 1; } i += 2; continue }
            '.' => out.push(Tok::Dot), ',' => out.push(Tok::Comma), '(' => out.push(Tok::Open), ')' => out.push(Tok::Close),
            _ => out.push(Tok::Other),
        }
        i += 1;
    }
    out
}

fn up(t: &Tok) -> Option<String> { match t { Tok::Word { text, quoted: false } => Some(text.to_uppercase()), _ => None } }
fn is_kw(t: &Tok, k: &str) -> bool { up(t).is_some_and(|u| u == k) }

/// Words that end a table's name and never are its alias.
const NOT_ALIAS: &[&str] = &["WHERE", "ON", "USING", "JOIN", "INNER", "LEFT", "RIGHT", "FULL", "OUTER", "CROSS", "NATURAL", "GROUP", "ORDER", "HAVING",
    "LIMIT", "OFFSET", "UNION", "EXCEPT", "INTERSECT", "SET", "VALUES", "SELECT", "FROM", "WINDOW", "FETCH", "FOR", "RETURNING", "LATERAL", "AS", "WITH",
    "STRAIGHT_JOIN", "PARTITION", "TABLESAMPLE", "QUALIFY", "DEFAULT", "OUTPUT", "TOP", "INTO", "MINUS", "CONNECT", "START", "PIVOT", "UNPIVOT", "USE",
    "IGNORE", "FORCE", "KEY", "INDEX", "OVERRIDING", "ASC", "DESC"];
/// After these a table is named.
const TABLE_KW: &[&str] = &["FROM", "JOIN", "UPDATE", "INTO", "DESCRIBE", "DESC", "TABLE", "TRUNCATE", "STRAIGHT_JOIN", "EXPLAIN"];

/// The tables a statement names (after FROM / JOIN / UPDATE / INTO / TABLE…, and after commas in a FROM), with aliases.
fn table_refs(t: &[Tok]) -> Vec<TableRef> {
    let mut out = vec![]; let mut i = 0;
    // in a FROM list (commas name more tables) until a clause word ends it
    let mut in_from = false; let mut depth = 0i32; let mut from_depth = 0i32;
    while i < t.len() {
        let u = up(&t[i]);
        match t[i] { Tok::Open => depth += 1, Tok::Close => { depth -= 1; if depth < from_depth { in_from = false; } } _ => {} }
        let starts = match u.as_deref() { Some(k) if TABLE_KW.contains(&k) => { if k == "FROM" { in_from = true; from_depth = depth; } !(k == "DESC" && out.is_empty() && i > 0) } _ => false }
            || (in_from && depth == from_depth && t[i] == Tok::Comma);
        if let Some(k) = u.as_deref() { if depth == from_depth && ["WHERE", "GROUP", "ORDER", "HAVING", "LIMIT", "SET", "UNION", "SELECT"].contains(&k) && k != "SELECT" || (k == "SELECT" && depth == from_depth && in_from) { in_from = false; } }
        if !starts { i += 1; continue }
        i += 1;
        // a name: word(.word)*
        let mut parts = vec![];
        while let Some(Tok::Word { text, quoted }) = t.get(i) {
            if !quoted && NOT_ALIAS.contains(&text.to_uppercase().as_str()) && parts.is_empty() { break }
            parts.push(text.clone()); i += 1;
            if t.get(i) == Some(&Tok::Dot) { i += 1; } else { break }
        }
        if parts.is_empty() { continue }
        let name = parts.pop().unwrap_or_default();
        let schema = parts.pop();
        let mut alias = None;
        if t.get(i).is_some_and(|x| is_kw(x, "AS")) { i += 1; }
        if let Some(Tok::Word { text, quoted }) = t.get(i) { if *quoted || !NOT_ALIAS.contains(&text.to_uppercase().as_str()) { alias = Some(text.clone()); i += 1; } }
        out.push(TableRef { schema, name, alias });
    }
    out
}

/// What completion should offer at `cursor` (bytes) in `text`.
pub fn context(text: &str, cursor: usize) -> Ctx {
    let cursor = (0..=cursor.min(text.len())).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let (s, e, inside) = statement_range(text, cursor);
    let stmt = &text[s..e];
    let before = &text[s..cursor];
    // what was typed of the name: letters, digits, _ and $ (and an opening quote)
    let plen: usize = before.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '$').map(char::len_utf8).sum();
    let mut start = cursor - plen; let prefix = text[start..cursor].to_string();
    let mut quote = None;
    if let Some(q) = text[..start].chars().last().filter(|c| matches!(c, '"' | '`' | '[')) {
        // an opening quote (an even number of them before means it opens)
        let n = text[s..start].matches(q).count();
        let opens = if q == '[' { text[s..start].matches('[').count() > text[s..start].matches(']').count() } else { n % 2 == 1 };
        if opens { quote = Some(q); start -= q.len_utf8(); }
    }
    let tables = table_refs(&tokens(stmt));
    if inside { return Ctx { want: Want::Nothing, prefix, start, quote, tables } }
    let toks = tokens(&text[s..start]);
    let n = toks.len();
    // after a dot: the names before it (a.b.)
    if n > 0 && toks[n - 1] == Tok::Dot {
        let mut q = vec![]; let mut j = n;
        while j >= 2 && toks[j - 1] == Tok::Dot { if let Tok::Word { text, .. } = &toks[j - 2] { q.insert(0, text.clone()); j -= 2; } else { break } }
        if !q.is_empty() { return Ctx { want: Want::Dotted(q), prefix, start, quote, tables } }
    }
    let last = toks.last().and_then(up);
    // INSERT INTO t ( a, b, … : t's columns
    if let Some(open) = toks.iter().rposition(|x| *x == Tok::Open) {
        let inner_ok = toks[open + 1..].iter().all(|x| matches!(x, Tok::Word { .. } | Tok::Comma));
        if inner_ok && open >= 2 {
            let mut j = open; let mut parts = vec![];
            while j >= 1 { if let Tok::Word { text, .. } = &toks[j - 1] { parts.insert(0, text.clone()); j -= 1; if j >= 1 && toks[j - 1] == Tok::Dot { j -= 1; continue } } break }
            if j >= 1 && is_kw(&toks[j - 1], "INTO") && !parts.is_empty() {
                let name = parts.pop().unwrap_or_default();
                return Ctx { want: Want::InsertColumns(TableRef { schema: parts.pop(), name, alias: None }), prefix, start, quote, tables }
            }
        }
    }
    let want = match last.as_deref() {
        Some(k) if TABLE_KW.contains(&k) => Want::Tables,
        Some("ON") => {
            // the table joined just before ON
            let refs = table_refs(&toks);
            match refs.last() { Some(r) if refs.len() >= 2 => Want::JoinOn(r.clone()), _ => Want::Any }
        }
        _ if toks.last() == Some(&Tok::Comma) => {
            // a comma inside a FROM list: another table
            let mut d = 0i32; let mut clause = None;
            for x in toks.iter().rev() { match x { Tok::Close => d += 1, Tok::Open => { if d == 0 { break } d -= 1 } _ if d == 0 => { if let Some(u) = up(x) { if ["FROM", "WHERE", "SELECT", "SET", "GROUP", "ORDER", "BY", "HAVING", "ON", "VALUES", "JOIN"].contains(&u.as_str()) { clause = Some(u); break } } } _ => {} } }
            if clause.as_deref() == Some("FROM") { Want::Tables } else { Want::Any }
        }
        _ => Want::Any,
    };
    Ctx { want, prefix, start, quote, tables }
}

/// Keywords of each dialect (the common ones first).
pub fn keywords(d: Dialect) -> Vec<&'static str> {
    let mut v = vec!["SELECT", "FROM", "WHERE", "AND", "OR", "NOT", "NULL", "IS", "IN", "EXISTS", "BETWEEN", "LIKE", "AS", "ON", "JOIN", "INNER JOIN",
        "LEFT JOIN", "RIGHT JOIN", "FULL JOIN", "CROSS JOIN", "GROUP BY", "ORDER BY", "HAVING", "DISTINCT", "UNION", "UNION ALL", "INSERT INTO", "VALUES",
        "UPDATE", "SET", "DELETE FROM", "CREATE TABLE", "CREATE INDEX", "CREATE VIEW", "ALTER TABLE", "DROP TABLE", "TRUNCATE TABLE", "ADD", "COLUMN",
        "PRIMARY KEY", "FOREIGN KEY", "REFERENCES", "UNIQUE", "DEFAULT", "CHECK", "CONSTRAINT", "CASE", "WHEN", "THEN", "ELSE", "END", "ASC", "DESC",
        "WITH", "OVER", "PARTITION BY", "BEGIN", "COMMIT", "ROLLBACK", "EXPLAIN", "TRUE", "FALSE", "ALL", "ANY", "INTO", "INDEX", "VIEW", "TABLE"];
    v.extend(match d {
        Dialect::My => vec!["LIMIT", "OFFSET", "SHOW TABLES", "SHOW DATABASES", "SHOW CREATE TABLE", "DESCRIBE", "USE", "AUTO_INCREMENT", "ENGINE",
            "ON DUPLICATE KEY UPDATE", "REPLACE INTO", "INSERT IGNORE", "STRAIGHT_JOIN", "UNSIGNED", "CHARSET", "COLLATE", "IF NOT EXISTS", "IF EXISTS",
            "START TRANSACTION", "LOCK TABLES", "UNLOCK TABLES", "PROCEDURE", "FUNCTION", "TRIGGER", "CALL", "DATABASE", "INTERVAL"],
        Dialect::Pg => vec!["LIMIT", "OFFSET", "RETURNING", "ILIKE", "SIMILAR TO", "ON CONFLICT", "DO NOTHING", "DO UPDATE", "SERIAL", "BIGSERIAL",
            "LATERAL", "MATERIALIZED VIEW", "REFRESH MATERIALIZED VIEW", "SCHEMA", "SEARCH_PATH", "VACUUM", "ANALYZE", "IF NOT EXISTS", "IF EXISTS",
            "GENERATED ALWAYS AS IDENTITY", "FILTER", "WINDOW", "INTERVAL", "EXTENSION", "FUNCTION", "PROCEDURE", "CALL", "LANGUAGE", "DISTINCT ON"],
        Dialect::Ora => vec!["FETCH FIRST", "ROWS ONLY", "OFFSET", "ROWNUM", "DUAL", "MERGE INTO", "CONNECT BY", "START WITH", "PRIOR", "MINUS",
            "SEQUENCE", "NEXTVAL", "CURRVAL", "SYNONYM", "PACKAGE", "PROCEDURE", "FUNCTION", "DECLARE", "EXCEPTION", "LOOP", "RETURN", "VARCHAR2",
            "NUMBER", "CLOB", "SYSDATE", "SYSTIMESTAMP", "PURGE", "INTERVAL"],
        Dialect::Mssql => vec!["TOP", "OFFSET", "FETCH NEXT", "ROWS ONLY", "IDENTITY", "NVARCHAR", "OUTPUT", "MERGE INTO", "GO", "EXEC", "DECLARE",
            "SET NOCOUNT ON", "WITH (NOLOCK)", "BEGIN TRANSACTION", "CROSS APPLY", "OUTER APPLY", "PIVOT", "UNPIVOT", "PROCEDURE", "FUNCTION", "SCHEMA",
            "IF OBJECT_ID", "USE", "DATABASE"],
        Dialect::Sqlite => vec!["LIMIT", "OFFSET", "AUTOINCREMENT", "INTEGER PRIMARY KEY", "WITHOUT ROWID", "PRAGMA", "ATTACH DATABASE", "DETACH",
            "INSERT OR REPLACE", "INSERT OR IGNORE", "ON CONFLICT", "RETURNING", "IF NOT EXISTS", "IF EXISTS", "VACUUM", "ANALYZE", "GLOB", "STRICT"],
        Dialect::Duck => vec!["LIMIT", "OFFSET", "RETURNING", "ILIKE", "QUALIFY", "PIVOT", "UNPIVOT", "SUMMARIZE", "DESCRIBE", "COPY", "EXPORT DATABASE",
            "IMPORT DATABASE", "ATTACH", "DETACH", "INSTALL", "LOAD", "PRAGMA", "SHOW TABLES", "EXCLUDE", "REPLACE", "SAMPLE", "USING SAMPLE",
            "ASOF JOIN", "POSITIONAL JOIN", "ANTI JOIN", "SEMI JOIN", "IF NOT EXISTS", "CREATE MACRO", "CREATE SEQUENCE"],
    });
    v
}

/// Built-in functions of each dialect (the common ones first).
pub fn functions(d: Dialect) -> Vec<&'static str> {
    let mut v = vec!["COUNT", "SUM", "AVG", "MIN", "MAX", "COALESCE", "NULLIF", "CAST", "UPPER", "LOWER", "TRIM", "LTRIM", "RTRIM", "REPLACE", "ABS",
        "ROUND", "FLOOR", "CEIL", "ROW_NUMBER", "RANK", "DENSE_RANK", "LAG", "LEAD", "FIRST_VALUE", "LAST_VALUE", "SUBSTRING", "LENGTH", "CONCAT"];
    v.extend(match d {
        Dialect::My => vec!["NOW", "CURDATE", "CURTIME", "DATE_FORMAT", "DATE_ADD", "DATE_SUB", "DATEDIFF", "TIMESTAMPDIFF", "UNIX_TIMESTAMP",
            "FROM_UNIXTIME", "STR_TO_DATE", "YEAR", "MONTH", "DAY", "HOUR", "IFNULL", "IF", "GROUP_CONCAT", "CONCAT_WS", "LEFT", "RIGHT", "LOCATE",
            "INSTR", "LPAD", "RPAD", "FORMAT", "JSON_EXTRACT", "JSON_UNQUOTE", "JSON_OBJECT", "JSON_ARRAY", "JSON_CONTAINS", "UUID", "LAST_INSERT_ID",
            "FOUND_ROWS", "DATABASE", "VERSION", "MD5", "SHA2", "RAND", "GREATEST", "LEAST", "CHAR_LENGTH", "REGEXP_REPLACE"],
        Dialect::Pg => vec!["NOW", "CURRENT_DATE", "CURRENT_TIMESTAMP", "DATE_TRUNC", "DATE_PART", "EXTRACT", "AGE", "TO_CHAR", "TO_DATE",
            "TO_TIMESTAMP", "STRING_AGG", "ARRAY_AGG", "JSON_AGG", "JSONB_AGG", "JSONB_BUILD_OBJECT", "JSON_BUILD_OBJECT", "JSONB_EXTRACT_PATH_TEXT",
            "JSONB_SET", "UNNEST", "GENERATE_SERIES", "ARRAY_LENGTH", "REGEXP_REPLACE", "REGEXP_MATCHES", "SPLIT_PART", "LEFT", "RIGHT", "POSITION",
            "GREATEST", "LEAST", "GEN_RANDOM_UUID", "MD5", "RANDOM", "PG_SIZE_PRETTY", "PG_TOTAL_RELATION_SIZE", "CURRENT_USER", "VERSION", "FORMAT",
            "TIME_BUCKET", "LOWER_INC"],
        Dialect::Ora => vec!["SYSDATE", "SYSTIMESTAMP", "TO_CHAR", "TO_DATE", "TO_NUMBER", "TO_TIMESTAMP", "TRUNC", "ADD_MONTHS", "MONTHS_BETWEEN",
            "LAST_DAY", "NVL", "NVL2", "DECODE", "LISTAGG", "SUBSTR", "INSTR", "LPAD", "RPAD", "REGEXP_LIKE", "REGEXP_REPLACE", "REGEXP_SUBSTR",
            "GREATEST", "LEAST", "SYS_GUID", "USER", "EXTRACT", "JSON_VALUE", "JSON_QUERY", "JSON_OBJECT", "MOD", "POWER"],
        Dialect::Mssql => vec!["GETDATE", "GETUTCDATE", "SYSDATETIME", "DATEADD", "DATEDIFF", "DATEPART", "DATENAME", "FORMAT", "CONVERT", "TRY_CAST",
            "TRY_CONVERT", "ISNULL", "IIF", "CHOOSE", "LEN", "CHARINDEX", "PATINDEX", "LEFT", "RIGHT", "STRING_AGG", "STRING_SPLIT", "STUFF", "NEWID",
            "SCOPE_IDENTITY", "OBJECT_ID", "DB_NAME", "SCHEMA_NAME", "JSON_VALUE", "JSON_QUERY", "OPENJSON", "EOMONTH", "SYSUTCDATETIME"],
        Dialect::Sqlite => vec!["DATE", "TIME", "DATETIME", "JULIANDAY", "STRFTIME", "UNIXEPOCH", "IFNULL", "IIF", "INSTR", "SUBSTR", "PRINTF",
            "GROUP_CONCAT", "TYPEOF", "RANDOM", "HEX", "QUOTE", "JSON", "JSON_EXTRACT", "JSON_OBJECT", "JSON_ARRAY", "JSON_GROUP_ARRAY", "JSON_EACH",
            "LAST_INSERT_ROWID", "CHANGES", "TOTAL", "LIKELIHOOD"],
        Dialect::Duck => vec!["NOW", "CURRENT_DATE", "DATE_TRUNC", "DATE_PART", "TIME_BUCKET", "STRFTIME", "STRPTIME", "EPOCH_MS", "TO_TIMESTAMP",
            "READ_CSV", "READ_CSV_AUTO", "READ_PARQUET", "READ_JSON", "READ_JSON_AUTO", "GLOB", "STRING_AGG", "LIST", "LIST_AGG", "ARRAY_AGG",
            "UNNEST", "GENERATE_SERIES", "RANGE", "REGEXP_MATCHES", "REGEXP_REPLACE", "STRUCT_PACK", "APPROX_COUNT_DISTINCT", "QUANTILE_CONT",
            "MEDIAN", "MODE", "ARG_MAX", "ARG_MIN", "HISTOGRAM", "LEFT", "RIGHT", "GREATEST", "LEAST", "UUID"],
    });
    v
}

/// A plain name needs no quotes in this dialect (letters, digits and _ , not starting with a digit, and in the case
/// the database folds unquoted names to).
fn plain(d: Dialect, name: &str) -> bool {
    let ok = !name.is_empty() && name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '$');
    if !ok { return false }
    if RESERVED.contains(&name.to_uppercase().as_str()) { return false }
    match d { Dialect::Pg | Dialect::Duck => !name.chars().any(|c| c.is_uppercase()), Dialect::Ora => !name.chars().any(|c| c.is_lowercase()), _ => true }
}
const RESERVED: &[&str] = &["SELECT", "FROM", "WHERE", "ORDER", "GROUP", "TABLE", "USER", "KEY", "INDEX", "DESC", "ASC", "LIMIT", "JOIN", "ON", "AND", "OR",
    "NOT", "NULL", "AS", "BY", "IN", "IS", "TO", "SET", "CHECK", "DEFAULT", "UNIQUE", "PRIMARY", "REFERENCES", "WITH", "CASE", "WHEN", "END", "ALL", "ANY"];

/// `name` as written in this dialect's SQL (quoted only when it has to be).
pub fn ident(d: Dialect, name: &str) -> String {
    if plain(d, name) { return name.to_string() }
    match d { Dialect::My => format!("`{}`", name.replace('`', "``")), Dialect::Mssql => format!("[{}]", name.replace(']', "]]")), _ => format!("\"{}\"", name.replace('"', "\"\"")) }
}
/// A name inside the quote the person opened.
fn in_quote(q: char, name: &str) -> String { let close = if q == '[' { ']' } else { q }; format!("{q}{}{close}", name.replace(close, &format!("{close}{close}"))) }

/// What a name matches of what was typed: 0 starts with it (case ignored), 1 contains it, None not at all.
fn score(label: &str, prefix: &str) -> Option<u8> {
    if prefix.is_empty() { return Some(0) }
    let (l, p) = (label.to_lowercase(), prefix.to_lowercase());
    if l.starts_with(&p) { Some(0) } else if p.len() >= 2 && l.contains(&p) { Some(1) } else { None }
}

/// The schema a table ref is in, and its name as the database has it (case ignored), or None (not listed there).
fn resolve(cat: &dyn Catalog, r: &TableRef, default_schema: &str, needs: &mut Vec<Need>) -> Option<(String, String)> {
    let schema = r.schema.clone().unwrap_or_else(|| default_schema.to_string());
    match cat.tables(&schema) {
        Some(list) => list.iter().find(|t| t.name.eq_ignore_ascii_case(&r.name)).map(|t| (schema.clone(), t.name.clone())),
        None => { needs.push(Need::Tables(schema.clone())); None }
    }
}
fn cols_of(cat: &dyn Catalog, schema: &str, table: &str, needs: &mut Vec<Need>) -> Option<TableCols> {
    let c = cat.columns(schema, table);
    if c.is_none() { needs.push(Need::Columns(schema.to_string(), table.to_string())); }
    c
}

/// The proposals at `cursor`, and what still has to be loaded to give them all (empty: complete).
pub fn complete(text: &str, cursor: usize, d: Dialect, default_schema: &str, cat: &dyn Catalog) -> (Ctx, Vec<Item>, Vec<Need>) {
    let ctx = context(text, cursor);
    let mut items: Vec<(u8, u8, Item)> = vec![]; let mut needs = vec![];
    let lower_kw = !ctx.prefix.is_empty() && ctx.prefix.chars().all(|c| !c.is_uppercase());
    let name = |n: &str| match ctx.quote { Some(q) => in_quote(q, n), None => ident(d, n) };
    let mut add = |items: &mut Vec<(u8, u8, Item)>, group: u8, label: &str, kind: ItemKind, detail: String, insert: String| {
        if let Some(s) = score(label, &ctx.prefix) { items.push((s, group, Item { label: label.to_string(), kind, detail, insert })); }
    };
    let tables_of = |items: &mut Vec<(u8, u8, Item)>, needs: &mut Vec<Need>, schema: &str, add: &mut dyn FnMut(&mut Vec<(u8, u8, Item)>, u8, &str, ItemKind, String, String), qualify: bool| {
        match cat.tables(schema) {
            Some(list) => for t in list { let k = if t.kind == "view" { ItemKind::View } else { ItemKind::Table }; let ins = if qualify { format!("{}.{}", ident(d, schema), name(&t.name)) } else { name(&t.name) }; add(items, 0, &t.name, k, k.word().to_string(), ins); },
            None => needs.push(Need::Tables(schema.to_string())),
        }
    };
    match &ctx.want {
        Want::Nothing => {}
        Want::Tables => {
            tables_of(&mut items, &mut needs, default_schema, &mut add, false);
            match cat.schemas() { Some(list) => for s in list { if s != default_schema { add(&mut items, 2, &s, ItemKind::Schema, "schema".into(), name(&s)); } }, None => needs.push(Need::Schemas) }
        }
        Want::Dotted(q) => {
            let last = q.last().cloned().unwrap_or_default();
            // an alias or a table of the statement
            let by_alias = ctx.tables.iter().find(|r| r.alias.as_deref().is_some_and(|a| a.eq_ignore_ascii_case(&last)))
                .or_else(|| ctx.tables.iter().find(|r| r.alias.is_none() && r.name.eq_ignore_ascii_case(&last) && (q.len() < 2 || r.schema.as_deref().is_some_and(|s| s.eq_ignore_ascii_case(&q[q.len() - 2])))))
                .cloned()
                .or_else(|| (q.len() >= 2).then(|| TableRef { schema: Some(q[q.len() - 2].clone()), name: last.clone(), alias: None }));
            let mut found = false;
            if let Some(r) = by_alias.clone() {
                if let Some((s, t)) = resolve(cat, &r, default_schema, &mut needs) {
                    found = true;
                    if let Some(c) = cols_of(cat, &s, &t, &mut needs) { for col in &c.columns { add(&mut items, 0, &col.name, ItemKind::Column, col.ty.clone(), name(&col.name)); } }
                }
            }
            if !found && q.len() == 1 {
                // a schema: its tables
                let is_schema = cat.schemas().map(|l| l.iter().find(|s| s.eq_ignore_ascii_case(&last)).cloned());
                match is_schema {
                    Some(Some(s)) => { tables_of(&mut items, &mut needs, &s, &mut add, false); if let Some(r) = cat.routines(&s) { for (n, k) in r { add(&mut items, 3, &n, if k.contains("PROC") { ItemKind::Procedure } else { ItemKind::Function }, k.to_lowercase(), name(&n)); } } }
                    Some(None) => { if by_alias.is_none() { let r = TableRef { schema: None, name: last.clone(), alias: None }; if let Some((s, t)) = resolve(cat, &r, default_schema, &mut needs) { if let Some(c) = cols_of(cat, &s, &t, &mut needs) { for col in &c.columns { add(&mut items, 0, &col.name, ItemKind::Column, col.ty.clone(), name(&col.name)); } } } } }
                    None => needs.push(Need::Schemas),
                }
            }
        }
        Want::InsertColumns(r) => {
            if let Some((s, t)) = resolve(cat, r, default_schema, &mut needs) {
                if let Some(c) = cols_of(cat, &s, &t, &mut needs) {
                    // DataGrip: the whole list at once, then each column
                    let all: Vec<String> = c.columns.iter().filter(|c| !c.extra.to_lowercase().contains("auto_increment") && !c.default.as_deref().unwrap_or("").starts_with("nextval(")).map(|c| ident(d, &c.name)).collect();
                    if all.len() > 1 && ctx.prefix.is_empty() { items.push((0, 0, Item { label: all.join(", "), kind: ItemKind::ColumnList, detail: "all columns".into(), insert: all.join(", ") })); }
                    for col in &c.columns { add(&mut items, 1, &col.name, ItemKind::Column, col.ty.clone(), name(&col.name)); }
                }
            }
        }
        Want::JoinOn(_) | Want::Any => {
            if let Want::JoinOn(right) = &ctx.want {
                // the joined table's foreign keys to a table before it, and theirs to it
                let refs: Vec<TableRef> = ctx.tables.iter().take_while(|r| *r != right).cloned().collect();
                let rn = right.alias.clone().unwrap_or(right.name.clone());
                if let Some((rs, rt)) = resolve(cat, right, default_schema, &mut needs) {
                    let rc = cols_of(cat, &rs, &rt, &mut needs);
                    for l in &refs {
                        let ln = l.alias.clone().unwrap_or(l.name.clone());
                        let Some((ls, lt)) = resolve(cat, l, default_schema, &mut needs) else { continue };
                        let mut conds = vec![];
                        if let Some(rc) = &rc { for f in rc.fks.iter().filter(|f| f.table.eq_ignore_ascii_case(&lt)) { conds.push(f.columns.iter().zip(&f.ref_columns).map(|(a, b)| format!("{}.{} = {}.{}", ident(d, &rn), ident(d, a), ident(d, &ln), ident(d, b))).collect::<Vec<_>>().join(" AND ")); } }
                        if let Some(lc) = cols_of(cat, &ls, &lt, &mut needs) { for f in lc.fks.iter().filter(|f| f.table.eq_ignore_ascii_case(&rt)) { conds.push(f.columns.iter().zip(&f.ref_columns).map(|(a, b)| format!("{}.{} = {}.{}", ident(d, &ln), ident(d, a), ident(d, &rn), ident(d, b))).collect::<Vec<_>>().join(" AND ")); } }
                        for c in conds { if score(&c, &ctx.prefix).is_some() { items.push((0, 0, Item { label: c.clone(), kind: ItemKind::Join, detail: "foreign key".into(), insert: c })); } }
                    }
                }
            }
            // the statement's columns (prefixed with the alias when two tables have it)
            let mut seen: Vec<(String, String)> = vec![];
            for r in ctx.tables.iter().take(6) {
                let Some((s, t)) = resolve(cat, r, default_schema, &mut needs) else { continue };
                if let Some(c) = cols_of(cat, &s, &t, &mut needs) { for col in c.columns { seen.push((col.name.clone(), format!("{} · {}", col.ty, r.alias.clone().unwrap_or(t.clone())))); } }
            }
            if !ctx.prefix.is_empty() || matches!(ctx.want, Want::Any) {
                for (n, det) in &seen { if !items.iter().any(|(_, _, i)| i.kind == ItemKind::Column && i.label == *n) { add(&mut items, 1, n, ItemKind::Column, det.clone(), name(n)); } }
            }
            if !ctx.prefix.is_empty() && ctx.quote.is_none() {
                for k in keywords(d) { let ins = if lower_kw { k.to_lowercase() } else { k.to_string() }; add(&mut items, 2, k, ItemKind::Keyword, "keyword".into(), ins); }
                for f in functions(d) { let ins = format!("{}(", if lower_kw { f.to_lowercase() } else { f.to_string() }); add(&mut items, 3, f, ItemKind::Function, "function".into(), ins); }
                match cat.routines(default_schema) {
                    Some(r) => for (n, k) in r { let kind = if k.to_uppercase().contains("PROC") { ItemKind::Procedure } else { ItemKind::Function }; add(&mut items, 3, &n, kind, k.to_lowercase(), format!("{}{}", name(&n), if kind == ItemKind::Function { "(" } else { "" })); },
                    None => needs.push(Need::Routines(default_schema.to_string())),
                }
                // a table name typed where a column could be (SELECT … FROM is not written yet)
                if ctx.tables.is_empty() { if let Some(list) = cat.tables(default_schema) { for t in list { let k = if t.kind == "view" { ItemKind::View } else { ItemKind::Table }; add(&mut items, 4, &t.name, k, k.word().into(), name(&t.name)); } } }
            }
        }
    }
    // exact case-insensitive duplicates once (a keyword that is also a function name stays both)
    items.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)).then_with(|| a.2.label.len().cmp(&b.2.label.len())).then_with(|| a.2.label.to_lowercase().cmp(&b.2.label.to_lowercase())));
    let mut out: Vec<Item> = vec![];
    for (_, _, i) in items { if !out.iter().any(|o| o.label == i.label && o.kind == i.kind) { out.push(i); } if out.len() >= 300 { break } }
    needs.dedup();
    (ctx, out, needs)
}

/// (0.14.0) Completion for the consoles that do not speak SQL: Redis commands and key prefixes (RedisInsight's
/// Workbench), MongoDB's `db.` collections, their methods, a collection's fields and the query operators (Studio 3T's
/// IntelliShell), Tern's vector commands and the collections. (where the replaced text starts, the items, what to load)
pub fn complete_kind(e: super::config::Engine, text: &str, cursor: usize, db: &str, cat: &dyn Catalog) -> (usize, Vec<Item>, Vec<Need>) {
    use super::config::Engine::*;
    let cursor = (0..=cursor.min(text.len())).rev().find(|i| text.is_char_boundary(*i)).unwrap_or(0);
    let line_start = text[..cursor].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let before = &text[line_start..cursor];
    let plen: usize = before.chars().rev().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | ':' | '-' | '.' ) && *c != '.').map(char::len_utf8).sum();
    let mut start = cursor - plen; let mut prefix = text[start..cursor].to_string();
    let mut items: Vec<(u8, Item)> = vec![]; let mut needs = vec![];
    let lower = !prefix.is_empty() && prefix.chars().all(|c| !c.is_uppercase());
    let mut add = |items: &mut Vec<(u8, Item)>, g: u8, label: &str, kind: ItemKind, detail: &str, insert: String, prefix: &str| { if let Some(sc) = score(label, prefix) { items.push((sc * 10 + g, Item { label: label.into(), kind, detail: detail.into(), insert })); } };
    match e {
        Redis | Valkey => {
            let words: Vec<&str> = before.split_whitespace().collect();
            let typing_first = words.is_empty() || (words.len() == 1 && !before.ends_with(' '));
            if typing_first { for (c, syn) in REDIS { add(&mut items, 0, c, ItemKind::Keyword, syn, if lower { c.to_lowercase() } else { c.to_string() }, &prefix); } }
            else {
                // a key: the groups the tree knows ("user:*" offers "user:")
                let pl: usize = before.chars().rev().take_while(|c| !c.is_whitespace()).map(char::len_utf8).sum();
                start = cursor - pl; prefix = text[start..cursor].to_string();
                match cat.tables(db) { Some(list) => for t in list { if t.name == "*" { continue } let p = t.name.trim_end_matches('*').to_string(); add(&mut items, 0, &p, ItemKind::Table, &format!("keys · {}", t.rows.map(|n| n.to_string()).unwrap_or_default()), p.clone(), &prefix); }, None => needs.push(Need::Tables(db.to_string())) }
            }
        }
        Mongodb => {
            let st_start = text[..cursor].rfind(';').map(|i| i + 1).unwrap_or(0);
            let stmt = &text[st_start..cursor];
            let dotted = before.trim_end_matches(|c: char| c.is_alphanumeric() || c == '_' || c == '$');
            if dotted.ends_with("db.") && !dotted.ends_with(".db.") {
                match cat.tables(db) { Some(list) => for t in list { add(&mut items, 0, &t.name, ItemKind::Table, &t.kind, t.name.clone(), &prefix); }, None => needs.push(Need::Tables(db.to_string())) }
                for m in ["getCollection", "getCollectionNames", "createCollection", "runCommand", "stats"] { add(&mut items, 2, m, ItemKind::Function, "db", format!("{m}("), &prefix); }
            } else if let Some(coll) = mongo_coll(dotted) {
                if dotted.ends_with('.') && dotted.trim_end_matches('.').ends_with(&coll) {
                    for (m, syn) in MONGO_METHODS { add(&mut items, 0, m, ItemKind::Function, syn, format!("{m}("), &prefix); }
                } else { let _ = coll; }
            }
            // inside an object: the collection's fields, or an operator after $
            if items.is_empty() && stmt.contains('{') {
                if let Some(coll) = mongo_coll(stmt) {
                    let pl: usize = before.chars().rev().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.')).map(char::len_utf8).sum();
                    start = cursor - pl; prefix = text[start..cursor].to_string();
                    if prefix.starts_with('$') { for (o, d) in MONGO_OPS { add(&mut items, 0, o, ItemKind::Keyword, d, o.to_string(), &prefix); } }
                    else { match cat.columns(db, &coll) { Some(c) => for col in c.columns { add(&mut items, 0, &col.name, ItemKind::Column, &col.ty, if col.name.contains(['.', '-', ' ']) { format!("'{}'", col.name) } else { col.name.clone() }, &prefix); }, None => needs.push(Need::Columns(db.to_string(), coll.clone())) } }
                }
            }
            if items.is_empty() && !prefix.is_empty() && before.trim_start() == prefix { for k in ["db.", "show collections", "show dbs", "use "] { add(&mut items, 0, k, ItemKind::Keyword, "", k.to_string(), &prefix); } }
        }
        Qdrant | Chroma | Weaviate | Milvus | Pinecone => {
            let words: Vec<&str> = before.split_whitespace().collect();
            let n = if before.ends_with(' ') { words.len() } else { words.len().saturating_sub(1) };
            if n == 0 { for (c, syn) in VECTOR_CMDS { add(&mut items, 0, c, ItemKind::Keyword, syn, c.to_string(), &prefix); } }
            else if n == 1 && !matches!(words[0], "collections" | "GET" | "POST" | "PUT" | "PATCH" | "DELETE") { match cat.tables(db) { Some(list) => for t in list { add(&mut items, 0, &t.name, ItemKind::Table, "collection", t.name.clone(), &prefix); }, None => needs.push(Need::Tables(db.to_string())) } }
        }
        _ => {}
    }
    items.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.label.len().cmp(&b.1.label.len())).then(a.1.label.cmp(&b.1.label)));
    let mut out: Vec<Item> = vec![]; for (_, i) in items { if !out.iter().any(|o| o.label == i.label) { out.push(i); } if out.len() >= 200 { break } }
    needs.dedup();
    (start, out, needs)
}
/// The collection a MongoDB statement is about: `db.name.…`, `db.getCollection('name')`, `db['name']`.
fn mongo_coll(s: &str) -> Option<String> {
    let i = s.rfind("db.")?; let rest = &s[i + 3..];
    if let Some(r) = rest.strip_prefix("getCollection(") { let r = r.trim_start_matches(['\'', '"']); return Some(r.chars().take_while(|c| *c != '\'' && *c != '"' && *c != ')').collect()) }
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-').collect();
    (!name.is_empty() && !["getCollection", "getCollectionNames", "createCollection", "runCommand", "stats"].contains(&name.as_str()) && rest[name.len()..].starts_with('.')).then_some(name)
}
const REDIS: &[(&str, &str)] = &[("GET", "GET key"), ("SET", "SET key value [EX s]"), ("DEL", "DEL key …"), ("EXISTS", "EXISTS key"), ("EXPIRE", "EXPIRE key seconds"), ("TTL", "TTL key"), ("PERSIST", "PERSIST key"),
    ("TYPE", "TYPE key"), ("KEYS", "KEYS pattern"), ("SCAN", "SCAN cursor MATCH p COUNT n"), ("RENAME", "RENAME key newkey"), ("INCR", "INCR key"), ("INCRBY", "INCRBY key n"), ("DECR", "DECR key"), ("APPEND", "APPEND key value"),
    ("MGET", "MGET key …"), ("MSET", "MSET key value …"), ("STRLEN", "STRLEN key"), ("HGET", "HGET key field"), ("HSET", "HSET key field value …"), ("HGETALL", "HGETALL key"), ("HDEL", "HDEL key field …"), ("HKEYS", "HKEYS key"),
    ("HLEN", "HLEN key"), ("HINCRBY", "HINCRBY key field n"), ("LPUSH", "LPUSH key value …"), ("RPUSH", "RPUSH key value …"), ("LPOP", "LPOP key"), ("RPOP", "RPOP key"), ("LRANGE", "LRANGE key start stop"), ("LLEN", "LLEN key"),
    ("SADD", "SADD key member …"), ("SREM", "SREM key member …"), ("SMEMBERS", "SMEMBERS key"), ("SISMEMBER", "SISMEMBER key member"), ("SCARD", "SCARD key"), ("ZADD", "ZADD key score member …"), ("ZRANGE", "ZRANGE key start stop [WITHSCORES]"),
    ("ZREM", "ZREM key member …"), ("ZSCORE", "ZSCORE key member"), ("ZCARD", "ZCARD key"), ("XADD", "XADD key * field value …"), ("XRANGE", "XRANGE key - +"), ("XLEN", "XLEN key"), ("PUBLISH", "PUBLISH channel message"),
    ("INFO", "INFO [section]"), ("DBSIZE", "DBSIZE"), ("PING", "PING"), ("MEMORY USAGE", "MEMORY USAGE key"), ("OBJECT ENCODING", "OBJECT ENCODING key"), ("JSON.GET", "JSON.GET key [path]"), ("JSON.SET", "JSON.SET key path json"),
    ("FT.SEARCH", "FT.SEARCH index query"), ("FLUSHDB", "FLUSHDB (every key!)"), ("CONFIG GET", "CONFIG GET parameter")];
const MONGO_METHODS: &[(&str, &str)] = &[("find", "find(filter, projection)"), ("findOne", "findOne(filter)"), ("countDocuments", "countDocuments(filter)"), ("aggregate", "aggregate([stages])"), ("distinct", "distinct(field, filter)"),
    ("insertOne", "insertOne(doc)"), ("insertMany", "insertMany([docs])"), ("updateOne", "updateOne(filter, update)"), ("updateMany", "updateMany(filter, update)"), ("replaceOne", "replaceOne(filter, doc)"),
    ("deleteOne", "deleteOne(filter)"), ("deleteMany", "deleteMany(filter)"), ("createIndex", "createIndex(keys, options)"), ("getIndexes", "getIndexes()"), ("dropIndex", "dropIndex(name)"), ("estimatedDocumentCount", "estimatedDocumentCount()"),
    ("findOneAndUpdate", "findOneAndUpdate(filter, update)"), ("drop", "drop()"), ("stats", "stats()")];
const MONGO_OPS: &[(&str, &str)] = &[("$eq", "equals"), ("$ne", "not equal"), ("$gt", "greater than"), ("$gte", "at least"), ("$lt", "less than"), ("$lte", "at most"), ("$in", "one of"), ("$nin", "none of"), ("$exists", "has the field"),
    ("$regex", "matches"), ("$and", "all of"), ("$or", "any of"), ("$not", "not"), ("$elemMatch", "an element matches"), ("$set", "update: set"), ("$unset", "update: remove"), ("$inc", "update: add"), ("$push", "update: append"),
    ("$pull", "update: remove from array"), ("$match", "stage"), ("$group", "stage"), ("$sort", "stage"), ("$project", "stage"), ("$limit", "stage"), ("$skip", "stage"), ("$lookup", "stage"), ("$unwind", "stage"), ("$count", "stage"), ("$sum", "accumulator"), ("$avg", "accumulator")];
const VECTOR_CMDS: &[(&str, &str)] = &[("search", "search <collection> {\"text\"|\"vector\"|\"id\", \"filter\", \"limit\"}"), ("get", "get <collection> {\"ids\"} or {\"filter\", \"limit\"}"), ("count", "count <collection> [filter]"),
    ("collections", "collections"), ("info", "info <collection>"), ("upsert", "upsert <collection> {\"id\", \"vector\", \"metadata\"}"), ("delete", "delete <collection> {\"ids\"} or {\"filter\"}"), ("create", "create <collection> {\"dims\", \"metric\"}"),
    ("drop", "drop <collection>"), ("GET", "GET /path (the database's API)"), ("POST", "POST /path {json}")];

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct Cat { schemas: Option<Vec<String>>, tables: HashMap<String, Vec<TableInfo>>, cols: HashMap<(String, String), TableCols>, routines: HashMap<String, Vec<(String, String)>> }
    impl Catalog for Cat {
        fn schemas(&self) -> Option<Vec<String>> { self.schemas.clone() }
        fn tables(&self, s: &str) -> Option<Vec<TableInfo>> { self.tables.get(s).cloned() }
        fn columns(&self, s: &str, t: &str) -> Option<TableCols> { self.cols.get(&(s.to_string(), t.to_string())).cloned() }
        fn routines(&self, s: &str) -> Option<Vec<(String, String)>> { self.routines.get(s).cloned() }
    }
    fn col(n: &str, ty: &str) -> Column { Column { name: n.into(), ty: ty.into(), ..Default::default() } }
    fn shop() -> Cat {
        let mut c = Cat { schemas: Some(vec!["shop".into(), "audit".into()]), ..Default::default() };
        c.tables.insert("shop".into(), vec![TableInfo { name: "users".into(), kind: "table".into(), ..Default::default() }, TableInfo { name: "orders".into(), kind: "table".into(), ..Default::default() },
            TableInfo { name: "paid_orders".into(), kind: "view".into(), ..Default::default() }, TableInfo { name: "Order Lines".into(), kind: "table".into(), ..Default::default() }]);
        c.tables.insert("audit".into(), vec![TableInfo { name: "events".into(), kind: "table".into(), ..Default::default() }]);
        c.cols.insert(("shop".into(), "users".into()), TableCols { columns: vec![col("id", "int"), col("email", "varchar(200)"), col("name", "varchar(100)")], fks: vec![] });
        c.cols.insert(("shop".into(), "orders".into()), TableCols { columns: vec![col("id", "int"), col("user_id", "int"), col("total", "decimal(10,2)")],
            fks: vec![ForeignKey { name: "fk_user".into(), columns: vec!["user_id".into()], table: "users".into(), ref_columns: vec!["id".into()] }] });
        c.cols.insert(("audit".into(), "events".into()), TableCols { columns: vec![col("at", "timestamp"), col("what", "text")], fks: vec![] });
        c.routines.insert("shop".into(), vec![("order_total".into(), "FUNCTION".into()), ("close_month".into(), "PROCEDURE".into())]);
        c
    }
    fn labels(text: &str, d: Dialect, cat: &Cat) -> Vec<String> { let at = text.find('|').unwrap(); let t = text.replace('|', ""); complete(&t, at, d, "shop", cat).1.into_iter().map(|i| i.label).collect() }
    fn want(text: &str) -> Want { let at = text.find('|').unwrap(); context(&text.replace('|', ""), at).want }

    #[test]
    fn the_context_parser_knows_where_the_cursor_is() {
        assert_eq!(want("select * from |"), Want::Tables);
        assert_eq!(want("SELECT * FROM users u JOIN |"), Want::Tables);
        assert_eq!(want("update |"), Want::Tables);
        assert_eq!(want("insert into |"), Want::Tables);
        assert_eq!(want("describe |"), Want::Tables);
        assert_eq!(want("select * from users, |"), Want::Tables);
        assert_eq!(want("select a, |"), Want::Any);
        assert_eq!(want("select u.| from users u"), Want::Dotted(vec!["u".into()]));
        assert_eq!(want("select * from shop.|"), Want::Dotted(vec!["shop".into()]));
        assert_eq!(want("select shop.users.| from shop.users"), Want::Dotted(vec!["shop".into(), "users".into()]));
        assert_eq!(want("select \"Order Lines\".| from \"Order Lines\""), Want::Dotted(vec!["Order Lines".into()]));
        assert_eq!(want("select 'from |'"), Want::Nothing);
        assert_eq!(want("select 1 -- from |"), Want::Nothing);
        assert_eq!(want("select 1 /* from | */"), Want::Nothing);
        assert!(matches!(want("insert into users (|"), Want::InsertColumns(r) if r.name == "users"));
        assert!(matches!(want("insert into shop.users (id, |"), Want::InsertColumns(r) if r.name == "users" && r.schema.as_deref() == Some("shop")));
        assert!(matches!(want("select * from users u join orders o on |"), Want::JoinOn(r) if r.name == "orders" && r.alias.as_deref() == Some("o")));
        // the second of two statements
        assert_eq!(want("select * from users;\nselect o.| from orders o"), Want::Dotted(vec!["o".into()]));
        let at = "select * from users; select * from orders o where o.".len();
        let c = context("select * from users; select * from orders o where o.", at);
        assert_eq!(c.tables, vec![TableRef { schema: None, name: "orders".into(), alias: Some("o".into()) }]);
        // the prefix and where it starts; an opened quote
        let c = context("select * from `us", 17);
        assert_eq!((c.prefix.as_str(), c.start, c.quote), ("us", 14, Some('`')));
        assert_eq!(want("select * from [|"), Want::Tables);
    }

    #[test]
    fn tables_aliases_and_quoted_names_are_read() {
        let t = table_refs(&tokens("SELECT * FROM shop.users AS u LEFT JOIN orders o ON o.user_id = u.id, \"Order Lines\" ol WHERE x = 1"));
        assert_eq!(t, vec![TableRef { schema: Some("shop".into()), name: "users".into(), alias: Some("u".into()) },
            TableRef { schema: None, name: "orders".into(), alias: Some("o".into()) }, TableRef { schema: None, name: "Order Lines".into(), alias: Some("ol".into()) }]);
        let t = table_refs(&tokens("update users set name = 'x' where id = 1"));
        assert_eq!(t, vec![TableRef { name: "users".into(), ..Default::default() }]);
        let t = table_refs(&tokens("select * from [dbo].[Users] u"));
        assert_eq!(t[0].schema.as_deref(), Some("dbo")); assert_eq!(t[0].name, "Users"); assert_eq!(t[0].alias.as_deref(), Some("u"));
    }

    #[test]
    fn proposals_follow_the_context() {
        let c = shop();
        let l = labels("select * from u|", Dialect::My, &c);
        assert_eq!(l.first().map(String::as_str), Some("users"), "{l:?}");
        assert!(!l.iter().any(|x| x == "UPDATE"), "no keywords where a table goes: {l:?}");
        let l = labels("select * from |", Dialect::My, &c);
        assert!(l.contains(&"paid_orders".into()) && l.contains(&"audit".into()), "{l:?}");
        assert_eq!(labels("select u.| from users u", Dialect::My, &c), vec!["id", "name", "email"]);
        assert_eq!(labels("select u.e| from users u", Dialect::My, &c), vec!["email"]);
        assert_eq!(labels("select users.na| from users", Dialect::My, &c), vec!["name"]);
        assert_eq!(labels("select * from audit.|", Dialect::My, &c), vec!["events"]);
        // a column of the statement's tables, keywords and functions elsewhere
        let l = labels("select tot| from orders", Dialect::My, &c);
        assert_eq!(l.first().map(String::as_str), Some("total"));
        let l = labels("select co| from orders", Dialect::Pg, &c);
        assert!(l.contains(&"COUNT".into()) && l.contains(&"COALESCE".into()), "{l:?}");
        let l = labels("select ord| from orders", Dialect::My, &c);
        assert!(l.contains(&"order_total".into()) && l.contains(&"ORDER BY".into()), "routines and keywords: {l:?}");
        // DataGrip's extras: the INSERT column list, a JOIN's ON from the foreign key
        let (_, items, _) = complete("insert into orders (", 20, Dialect::My, "shop", &c);
        assert_eq!(items[0].insert, "id, user_id, total");
        let t = "select * from users u join orders o on "; let (_, items, _) = complete(t, t.len(), Dialect::My, "shop", &c);
        assert_eq!(items[0].insert, "o.user_id = u.id", "{items:?}");
        // nothing in a string
        assert!(labels("select 'u|'", Dialect::My, &c).is_empty());
    }

    #[test]
    fn names_are_quoted_as_each_dialect_wants() {
        let c = shop();
        let t = "select * from Ord"; let (_, items, _) = complete(t, t.len(), Dialect::My, "shop", &c);
        assert!(items.iter().any(|i| i.label == "Order Lines" && i.insert == "`Order Lines`"), "{items:?}");
        let (_, items, _) = complete(t, t.len(), Dialect::Pg, "shop", &c);
        assert!(items.iter().any(|i| i.insert == "\"Order Lines\""));
        let (_, items, _) = complete(t, t.len(), Dialect::Mssql, "shop", &c);
        assert!(items.iter().any(|i| i.insert == "[Order Lines]"));
        assert_eq!(ident(Dialect::Pg, "Users"), "\"Users\""); assert_eq!(ident(Dialect::Ora, "users"), "\"users\""); assert_eq!(ident(Dialect::Ora, "USERS"), "USERS");
        assert_eq!(ident(Dialect::My, "order"), "`order`");
        // an opened quote is closed
        let t = "select * from \"Ord"; let (ctx, items, _) = complete(t, t.len(), Dialect::Pg, "shop", &c);
        assert_eq!(ctx.start, 14); assert!(items.iter().any(|i| i.insert == "\"Order Lines\""));
        // keywords follow the case typed
        let t = "select * from users whe"; let (_, items, _) = complete(t, t.len(), Dialect::My, "shop", &c);
        assert!(items.iter().any(|i| i.insert == "where"));
    }

    #[test]
    fn each_dialect_has_its_own_words() {
        assert!(functions(Dialect::My).contains(&"GROUP_CONCAT") && !functions(Dialect::Pg).contains(&"GROUP_CONCAT"));
        assert!(functions(Dialect::Pg).contains(&"STRING_AGG") && functions(Dialect::Pg).contains(&"DATE_TRUNC"));
        assert!(functions(Dialect::Ora).contains(&"NVL") && keywords(Dialect::Ora).contains(&"DUAL"));
        assert!(functions(Dialect::Mssql).contains(&"GETDATE") && keywords(Dialect::Mssql).contains(&"TOP"));
        assert!(keywords(Dialect::Sqlite).contains(&"PRAGMA") && functions(Dialect::Sqlite).contains(&"STRFTIME"));
        assert!(functions(Dialect::Duck).contains(&"READ_PARQUET") && keywords(Dialect::Duck).contains(&"QUALIFY"));
        for d in [Dialect::My, Dialect::Pg, Dialect::Ora, Dialect::Mssql, Dialect::Sqlite, Dialect::Duck] {
            let k = keywords(d); let f = functions(d);
            for w in &k { assert_eq!(k.iter().filter(|x| *x == w).count(), 1, "{d:?} keyword {w} twice"); }
            for w in &f { assert_eq!(f.iter().filter(|x| *x == w).count(), 1, "{d:?} function {w} twice"); }
        }
    }

    #[test]
    fn what_is_missing_is_asked_for_once() {
        // nothing loaded: the tables and then the columns are needed
        let c = Cat { schemas: Some(vec!["shop".into()]), ..Default::default() };
        let t = "select u. from users u"; let (_, items, needs) = complete(t, 9, Dialect::My, "shop", &c);
        assert!(items.is_empty()); assert_eq!(needs, vec![Need::Tables("shop".into())]);
        let mut c = shop(); c.cols.remove(&("shop".into(), "users".into()));
        let (_, _, needs) = complete(t, 9, Dialect::My, "shop", &c);
        assert_eq!(needs, vec![Need::Columns("shop".into(), "users".into())]);
        let c = shop(); let (_, items, needs) = complete(t, 9, Dialect::My, "shop", &c);
        assert!(needs.is_empty() && items.len() == 3);
    }

    #[test]
    fn redis_mongo_and_vector_consoles_complete_their_own_words() {
        use crate::core::db::config::Engine;
        let mut c = shop();
        c.tables.insert("db0".into(), vec![TableInfo { name: "*".into(), kind: "keys".into(), rows: Some(10), ..Default::default() }, TableInfo { name: "user:*".into(), kind: "keys".into(), rows: Some(4), ..Default::default() }, TableInfo { name: "session:*".into(), kind: "keys".into(), rows: Some(6), ..Default::default() }]);
        let l = |e: Engine, t: &str, db: &str, c: &Cat| complete_kind(e, t, t.len(), db, c).1.into_iter().map(|i| i.insert).collect::<Vec<_>>();
        assert!(l(Engine::Redis, "hge", "db0", &c).contains(&"hgetall".to_string()), "commands, in the case typed");
        assert!(l(Engine::Redis, "HGE", "db0", &c).contains(&"HGETALL".to_string()));
        assert_eq!(l(Engine::Redis, "GET us", "db0", &c), vec!["user:"], "a key's group");
        assert_eq!(l(Engine::Mongodb, "db.or", "shop", &c).first().map(String::as_str), Some("orders"), "a collection after db.");
        assert!(l(Engine::Mongodb, "db.orders.fi", "shop", &c).contains(&"find(".to_string()), "its methods");
        assert_eq!(l(Engine::Mongodb, "db.orders.find({tot", "shop", &c), vec!["total"], "its fields inside the filter");
        assert!(l(Engine::Mongodb, "db.orders.find({total: {$g", "shop", &c).contains(&"$gt".to_string()), "operators after $");
        let (_, _, needs) = complete_kind(Engine::Mongodb, "db.lines.find({x", 16, "shop", &c);
        assert_eq!(needs, vec![Need::Columns("shop".into(), "lines".into())], "a collection's fields are read once");
        assert!(l(Engine::Qdrant, "sea", "default", &c).contains(&"search".to_string()));
        c.tables.insert("default".into(), vec![TableInfo { name: "docs".into(), kind: "collection".into(), ..Default::default() }]);
        assert_eq!(l(Engine::Qdrant, "search d", "default", &c), vec!["docs"], "a collection after the command");
    }
}
