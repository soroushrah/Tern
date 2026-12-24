//! A database connection as you set it up (the password is in the Keychain, never here).
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Engine { #[default] Mariadb, Mysql, Postgres, Oracle,
    /// (0.14.0) Microsoft SQL Server (and Azure SQL), through TDS
    Mssql,
    /// (0.14.0) a file on the machine that opens it
    Sqlite, Duckdb,
    /// (0.14.0) key-value: Redis and Valkey (one driver)
    Redis, Valkey,
    /// (0.14.0) documents
    Mongodb,
    /// (0.14.0) time series (v1, v2 and v3 over HTTP)
    Influxdb,
    /// (0.14.0) vector databases (their HTTP APIs)
    Qdrant, Chroma, Weaviate, Milvus, Pinecone }

/// The groups of the type picker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group { Sql, KeyValue, Documents, TimeSeries, Analytics, Vector }
impl Group {
    pub fn label(self) -> &'static str { match self { Group::Sql => "SQL", Group::KeyValue => "Key-value", Group::Documents => "Documents", Group::TimeSeries => "Time series", Group::Analytics => "Analytics", Group::Vector => "Vector" } }
    pub const ALL: [Group; 6] = [Group::Sql, Group::KeyValue, Group::Documents, Group::TimeSeries, Group::Analytics, Group::Vector];
}
/// What the connection dialog asks for, after the type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form { /** host, port, user, password, database */ Server, /** a file */ File, /** an address (URL) and an API key */ Address }

impl Engine {
    pub const ALL: [Engine; 16] = [Engine::Mariadb, Engine::Mysql, Engine::Postgres, Engine::Oracle, Engine::Mssql, Engine::Sqlite, Engine::Duckdb, Engine::Redis, Engine::Valkey,
        Engine::Mongodb, Engine::Influxdb, Engine::Qdrant, Engine::Chroma, Engine::Weaviate, Engine::Milvus, Engine::Pinecone];
    pub fn label(self) -> &'static str {
        match self { Engine::Mariadb => "MariaDB", Engine::Mysql => "MySQL", Engine::Postgres => "PostgreSQL", Engine::Oracle => "Oracle", Engine::Mssql => "SQL Server",
            Engine::Sqlite => "SQLite", Engine::Duckdb => "DuckDB", Engine::Redis => "Redis", Engine::Valkey => "Valkey", Engine::Mongodb => "MongoDB", Engine::Influxdb => "InfluxDB",
            Engine::Qdrant => "Qdrant", Engine::Chroma => "Chroma", Engine::Weaviate => "Weaviate", Engine::Milvus => "Milvus", Engine::Pinecone => "Pinecone" }
    }
    pub fn default_port(self) -> u16 {
        match self { Engine::Mariadb | Engine::Mysql => 3306, Engine::Postgres => 5432, Engine::Oracle => 1521, Engine::Mssql => 1433, Engine::Redis | Engine::Valkey => 6379,
            Engine::Mongodb => 27017, Engine::Influxdb => 8086, Engine::Qdrant => 6333, Engine::Chroma => 8000, Engine::Weaviate => 8080, Engine::Milvus => 19530,
            Engine::Pinecone | Engine::Sqlite | Engine::Duckdb => 0 }
    }
    pub fn group(self) -> Group {
        match self { Engine::Redis | Engine::Valkey => Group::KeyValue, Engine::Mongodb => Group::Documents, Engine::Influxdb => Group::TimeSeries, Engine::Duckdb => Group::Analytics,
            Engine::Qdrant | Engine::Chroma | Engine::Weaviate | Engine::Milvus | Engine::Pinecone => Group::Vector, _ => Group::Sql }
    }
    pub fn form(self) -> Form {
        match self { Engine::Sqlite | Engine::Duckdb => Form::File, Engine::Influxdb | Engine::Qdrant | Engine::Chroma | Engine::Weaviate | Engine::Milvus | Engine::Pinecone => Form::Address, _ => Form::Server }
    }
    /// Its console speaks SQL (completion, the safety rules, explain).
    pub fn sql(self) -> bool { matches!(self.group(), Group::Sql | Group::Analytics) }
    /// Changes can wait in a transaction of the database itself; the others wait in Tern and run at Commit.
    pub fn transactional(self) -> bool { self.sql() }
    /// A schema change commits at once (and with it what waits): MariaDB, MySQL and Oracle.
    pub fn ddl_commits(self) -> bool { matches!(self, Engine::Mariadb | Engine::Mysql | Engine::Oracle) }
    /// The word for its first level under a connection, and for what is under that.
    pub fn level_words(self) -> (&'static str, &'static str) {
        match self { Engine::Postgres | Engine::Oracle | Engine::Mssql | Engine::Duckdb => ("schema", "table"), Engine::Sqlite => ("database", "table"), Engine::Redis | Engine::Valkey => ("database", "key group"),
            Engine::Mongodb => ("database", "collection"), Engine::Influxdb => ("database", "measurement"), Engine::Qdrant | Engine::Chroma | Engine::Weaviate | Engine::Milvus | Engine::Pinecone => ("database", "collection"),
            _ => ("database", "table") }
    }
    /// The language its console takes (said on the console and to Claude).
    pub fn language(self) -> &'static str {
        match self { Engine::Redis | Engine::Valkey => "Redis commands", Engine::Mongodb => "MongoDB shell (db.collection.find(…))", Engine::Influxdb => "SQL (InfluxDB 3) or InfluxQL",
            Engine::Qdrant | Engine::Chroma | Engine::Weaviate | Engine::Milvus | Engine::Pinecone => "Tern's vector commands (search, get, upsert, delete)", _ => "SQL" }
    }
}

/// (0.14.0) A type in the picker: a database Tern speaks to with one of its drivers (wire-compatible ones included), with its default port.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Flavor { pub id: &'static str, pub label: &'static str, pub engine: Engine, pub port: u16, pub group: Group, /** often used: on top */ pub top: bool, pub note: &'static str }
pub const FLAVORS: &[Flavor] = &[
    Flavor { id: "postgres", label: "PostgreSQL", engine: Engine::Postgres, port: 5432, group: Group::Sql, top: true, note: "" },
    Flavor { id: "mysql", label: "MySQL", engine: Engine::Mysql, port: 3306, group: Group::Sql, top: true, note: "" },
    Flavor { id: "sqlite", label: "SQLite", engine: Engine::Sqlite, port: 0, group: Group::Sql, top: true, note: "a file" },
    Flavor { id: "mssql", label: "SQL Server", engine: Engine::Mssql, port: 1433, group: Group::Sql, top: true, note: "also Azure SQL" },
    Flavor { id: "mariadb", label: "MariaDB", engine: Engine::Mariadb, port: 3306, group: Group::Sql, top: true, note: "" },
    Flavor { id: "redis", label: "Redis", engine: Engine::Redis, port: 6379, group: Group::KeyValue, top: true, note: "" },
    Flavor { id: "mongodb", label: "MongoDB", engine: Engine::Mongodb, port: 27017, group: Group::Documents, top: true, note: "" },
    Flavor { id: "oracle", label: "Oracle", engine: Engine::Oracle, port: 1521, group: Group::Sql, top: false, note: "" },
    Flavor { id: "supabase", label: "Supabase", engine: Engine::Postgres, port: 5432, group: Group::Sql, top: false, note: "PostgreSQL" },
    Flavor { id: "neon", label: "Neon", engine: Engine::Postgres, port: 5432, group: Group::Sql, top: false, note: "PostgreSQL" },
    Flavor { id: "cockroachdb", label: "CockroachDB", engine: Engine::Postgres, port: 26257, group: Group::Sql, top: false, note: "PostgreSQL protocol" },
    Flavor { id: "yugabytedb", label: "YugabyteDB", engine: Engine::Postgres, port: 5433, group: Group::Sql, top: false, note: "PostgreSQL protocol" },
    Flavor { id: "tidb", label: "TiDB", engine: Engine::Mysql, port: 4000, group: Group::Sql, top: false, note: "MySQL protocol" },
    Flavor { id: "planetscale", label: "PlanetScale", engine: Engine::Mysql, port: 3306, group: Group::Sql, top: false, note: "MySQL protocol" },
    Flavor { id: "turso", label: "Turso / libSQL file", engine: Engine::Sqlite, port: 0, group: Group::Sql, top: false, note: "a local file" },
    Flavor { id: "valkey", label: "Valkey", engine: Engine::Valkey, port: 6379, group: Group::KeyValue, top: false, note: "" },
    Flavor { id: "influxdb", label: "InfluxDB", engine: Engine::Influxdb, port: 8086, group: Group::TimeSeries, top: false, note: "v1, v2, v3" },
    Flavor { id: "timescaledb", label: "TimescaleDB", engine: Engine::Postgres, port: 5432, group: Group::TimeSeries, top: false, note: "PostgreSQL" },
    Flavor { id: "questdb", label: "QuestDB", engine: Engine::Postgres, port: 8812, group: Group::TimeSeries, top: false, note: "PostgreSQL protocol" },
    Flavor { id: "duckdb", label: "DuckDB", engine: Engine::Duckdb, port: 0, group: Group::Analytics, top: false, note: "a file; CSV, Parquet, JSON" },
    Flavor { id: "qdrant", label: "Qdrant", engine: Engine::Qdrant, port: 6333, group: Group::Vector, top: false, note: "" },
    Flavor { id: "chroma", label: "Chroma", engine: Engine::Chroma, port: 8000, group: Group::Vector, top: false, note: "" },
    Flavor { id: "weaviate", label: "Weaviate", engine: Engine::Weaviate, port: 8080, group: Group::Vector, top: false, note: "" },
    Flavor { id: "milvus", label: "Milvus", engine: Engine::Milvus, port: 19530, group: Group::Vector, top: false, note: "also Zilliz Cloud" },
    Flavor { id: "pinecone", label: "Pinecone", engine: Engine::Pinecone, port: 0, group: Group::Vector, top: false, note: "" },
    Flavor { id: "pgvector", label: "pgvector", engine: Engine::Postgres, port: 5432, group: Group::Vector, top: false, note: "PostgreSQL" },
];
/// (review 0.14.0) A connection string's password taken out (it goes to the Keychain, never into Tern's files or the
/// connection's name): `mongodb://ann:secret@h/db` → (`mongodb://ann@h/db`, Some("secret")). Percent-escapes are read.
pub fn split_url_password(s: &str) -> (String, Option<String>) {
    let Some((scheme, rest)) = s.split_once("://") else { return (s.to_string(), None) };
    let auth_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let Some(at) = rest[..auth_end].rfind('@') else { return (s.to_string(), None) };
    let creds = &rest[..at];
    let Some((user, pw)) = creds.split_once(':') else { return (s.to_string(), None) };
    let dec = |x: &str| { let b = x.as_bytes(); let mut o = vec![]; let mut i = 0; while i < b.len() { if b[i] == b'%' && i + 2 < b.len() { if let Ok(v) = u8::from_str_radix(std::str::from_utf8(&b[i + 1..(i + 3).min(b.len())]).unwrap_or("zz"), 16) { o.push(v); i += 3; continue } } o.push(b[i]); i += 1; } String::from_utf8_lossy(&o).to_string() };
    let user_part = if user.is_empty() { String::new() } else { format!("{user}@") };
    (format!("{scheme}://{user_part}{}", &rest[at + 1..]), Some(dec(pw)).filter(|p| !p.is_empty()))
}
pub fn flavor(id: &str) -> Option<&'static Flavor> { FLAVORS.iter().find(|f| f.id == id) }
/// The picker's entries matching what was typed (name, group or note), the often-used first.
pub fn flavors_matching(q: &str) -> Vec<&'static Flavor> {
    let q = q.trim().to_lowercase();
    let mut v: Vec<&Flavor> = FLAVORS.iter().filter(|f| q.is_empty() || f.label.to_lowercase().contains(&q) || f.id.contains(&q) || f.group.label().to_lowercase().contains(&q) || f.note.to_lowercase().contains(&q) || f.engine.label().to_lowercase().contains(&q)).collect();
    v.sort_by_key(|f| { let l = f.label.to_lowercase(); (!(q.is_empty() || l.starts_with(&q)), !f.top) });
    v
}

/// (0.14.0) How a vector connection turns text into a vector for a similarity search: an OpenAI-compatible embeddings
/// endpoint (OpenAI, Ollama's /v1, a local server…) and its model; its key is in the Keychain ("<id>#embed"). Empty:
/// the database's own (Weaviate's vectorizer, Pinecone's integrated model, Qdrant Cloud inference), else search by a
/// vector or a record's id only.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Embed { #[serde(default)] pub url: String, #[serde(default)] pub model: String }

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Env { #[default] Local, Dev, Staging, Prod }
impl Env {
    pub fn label(self) -> &'static str { match self { Env::Local => "local", Env::Dev => "dev", Env::Staging => "staging", Env::Prod => "prod" } }
    /// Auto-commit on local and dev; manual on staging and prod.
    pub fn auto_commit(self) -> bool { matches!(self, Env::Local | Env::Dev) }
}

/// What Claude may do with this connection: each is its own switch.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allow { pub schema: bool, pub read: bool, pub write: bool, pub ddl: bool,
    /// changes run without asking (Tern answers Claude Code's question itself); on staging and prod they still wait for Commit
    #[serde(default, rename = "writeAuto")] pub write_auto: bool,
    #[serde(default, rename = "ddlAuto")] pub ddl_auto: bool }
impl Default for Allow { fn default() -> Self { Allow { schema: true, read: false, write: false, ddl: false, write_auto: false, ddl_auto: false } } }
impl Allow {
    /// Claude's change `sql` runs without asking: allowed, and set to Auto for its kind (one data or schema change).
    pub fn auto_for(&self, sql: &str) -> bool { self.auto_for_in(Engine::Mariadb, sql) }
    /// (0.14.0) In the connection's own language.
    pub fn auto_for_in(&self, e: Engine, sql: &str) -> bool {
        let st = super::safety::split_for(e, sql);
        let [one] = st.as_slice() else { return false };
        match one.kind { super::safety::Kind::Write => self.write && self.write_auto, super::safety::Kind::Schema => self.ddl && self.ddl_auto, _ => false }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DbConn {
    pub id: String,
    pub name: String,
    #[serde(default)] pub engine: Engine,
    pub host: String,
    #[serde(default)] pub port: u16,
    #[serde(default)] pub user: String,
    /// the database to open (empty: choose in the panel)
    #[serde(default)] pub database: String,
    #[serde(default)] pub ssh: Option<super::tunnel::Ssh>,
    /// (0.9.9) through a Tern machine (its id): the database as that machine reaches it ("": directly, or through SSH)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub via: String,
    /// (0.10.0) that machine's name, for what is said about it (its short ID otherwise)
    #[serde(default, rename = "viaName", skip_serializing_if = "String::is_empty")] pub via_name: String,
    #[serde(default)] pub env: Env,
    /// None: by the environment (auto on local/dev, manual on staging/prod)
    #[serde(default)] pub auto_commit: Option<bool>,
    #[serde(default)] pub allow: Allow,
    /// a remote project's connection opens on this Mac instead of the other one
    #[serde(default)] pub from_here: bool,
    /// shown in every project, not only the one it was added to
    #[serde(default)] pub global: bool,
    /// tables and columns Claude does not see (a column as "table.column")
    #[serde(default)] pub hidden: Vec<String>,
    /// (0.14.0) the type as picked (a wire-compatible database: "cockroachdb", "tidb"…; empty: the engine itself)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub flavor: String,
    /// (0.14.0) SQLite / DuckDB: the file, on the machine that opens the connection
    #[serde(default, skip_serializing_if = "String::is_empty")] pub file: String,
    /// (0.14.0) vector databases: how text becomes a vector
    #[serde(default, skip_serializing_if = "Option::is_none")] pub embed: Option<Embed>,
    /// a console's own database session (not saved): its key in the open sessions; the password stays the connection's
    /// the schema a console works in (not saved): PostgreSQL search_path, Oracle CURRENT_SCHEMA, MariaDB the database
    #[serde(default, skip_serializing_if = "Option::is_none")] pub schema: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub session: Option<String>,
}
impl DbConn {
    /// (0.18.1) Reached the same way, at the same place, as the same user, committing the same way: an open session is good
    /// for both.
    pub fn same_place(&self, o: &DbConn) -> bool {
        (self.engine, &self.host, self.port(), &self.user, &self.database, &self.file, &self.ssh, &self.via) == (o.engine, &o.host, o.port(), &o.user, &o.database, &o.file, &o.ssh, &o.via)
            && (self.auto_commit(), self.claude_commits_itself(), &self.embed) == (o.auto_commit(), o.claude_commits_itself(), &o.embed)
    }
    /// The open session this configuration uses: a console's own, or the connection's.
    pub fn key(&self) -> String { self.session.clone().unwrap_or_else(|| self.id.clone()) }
    /// What the tree's level under the connection opens by itself, and a new console works in: MariaDB's database, or
    /// PostgreSQL's "public" schema, or the Oracle user's own schema.
    pub fn default_db(&self) -> String {
        match self.engine { Engine::Postgres => "public".into(), Engine::Oracle => self.user.to_uppercase(), Engine::Mssql => "dbo".into(), Engine::Sqlite => "main".into(),
            Engine::Duckdb => "main".into(), Engine::Redis | Engine::Valkey => if self.database.is_empty() { "db0".into() } else if self.database.starts_with("db") { self.database.clone() } else { format!("db{}", self.database) },
            Engine::Qdrant | Engine::Weaviate | Engine::Pinecone => "default".into(), Engine::Chroma | Engine::Milvus => if self.database.is_empty() { "default".into() } else { self.database.clone() },
            _ => self.database.clone() }
    }
    /// The word for the level under a connection.
    pub fn level_word(&self) -> &'static str { self.engine.level_words().0 }
    /// What the person picked: a wire-compatible database's own name, else the engine's.
    pub fn type_label(&self) -> &'static str { flavor(&self.flavor).filter(|f| f.engine == self.engine).map(|f| f.label).unwrap_or(self.engine.label()) }
    pub fn port(&self) -> u16 { if self.port == 0 { self.engine.default_port() } else { self.port } }
    pub fn auto_commit(&self) -> bool { self.auto_commit.unwrap_or(self.env.auto_commit()) }
    /// Claude's writes here run in a transaction you commit (always on staging and prod).
    pub fn claude_commits_itself(&self) -> bool { self.auto_commit() && !matches!(self.env, Env::Staging | Env::Prod) }
    pub fn subtitle(&self) -> String {
        let at = match (self.engine.form(), &self.ssh) {
            (Form::File, _) => std::path::Path::new(&self.file).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or(self.file.clone()),
            (Form::Address, None) => self.host.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string(),
            (_, Some(s)) => format!("{} via {}", self.host, s.host),
            (_, None) => format!("{}:{}", self.host, self.port()),
        };
        format!("{} · {} · {}", self.type_label(), at, self.env.label())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_connection_strings_password_is_taken_out() {
        use super::split_url_password as s;
        assert_eq!(s("mongodb://ann:se%40cret@db.x:27017/app?authSource=admin"), ("mongodb://ann@db.x:27017/app?authSource=admin".into(), Some("se@cret".into())));
        assert_eq!(s("redis://:pw@cache.x:6379/2"), ("redis://cache.x:6379/2".into(), Some("pw".into())));
        assert_eq!(s("mongodb+srv://ann@c.x/"), ("mongodb+srv://ann@c.x/".into(), None));
        assert_eq!(s("127.0.0.1"), ("127.0.0.1".into(), None));
    }
}
