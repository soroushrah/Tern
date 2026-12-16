//! A database connection as you set it up (the password is in the Keychain, never here).
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Engine { #[default] Mariadb, Mysql, Postgres, Oracle }
impl Engine {
    pub fn label(self) -> &'static str { match self { Engine::Mariadb => "MariaDB", Engine::Mysql => "MySQL", Engine::Postgres => "PostgreSQL", Engine::Oracle => "Oracle" } }
    pub fn default_port(self) -> u16 { match self { Engine::Mariadb | Engine::Mysql => 3306, Engine::Postgres => 5432, Engine::Oracle => 1521 } }
    /// Ready in this version.
    pub fn ready(self) -> bool { true }
}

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
    pub fn auto_for(&self, sql: &str) -> bool {
        let st = super::safety::split(sql);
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
    /// a console's own database session (not saved): its key in the open sessions; the password stays the connection's
    /// the schema a console works in (not saved): PostgreSQL search_path, Oracle CURRENT_SCHEMA, MariaDB the database
    #[serde(default, skip_serializing_if = "Option::is_none")] pub schema: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub session: Option<String>,
}
impl DbConn {
    /// The open session this configuration uses: a console's own, or the connection's.
    pub fn key(&self) -> String { self.session.clone().unwrap_or_else(|| self.id.clone()) }
    /// What the tree's level under the connection opens by itself, and a new console works in: MariaDB's database, or
    /// PostgreSQL's "public" schema, or the Oracle user's own schema.
    pub fn default_db(&self) -> String {
        match self.engine { Engine::Postgres => "public".into(), Engine::Oracle => self.user.to_uppercase(), _ => self.database.clone() }
    }
    /// The word for the level under a connection.
    pub fn level_word(&self) -> &'static str { match self.engine { Engine::Postgres | Engine::Oracle => "schema", _ => "database" } }
    pub fn port(&self) -> u16 { if self.port == 0 { self.engine.default_port() } else { self.port } }
    pub fn auto_commit(&self) -> bool { self.auto_commit.unwrap_or(self.env.auto_commit()) }
    /// Claude's writes here run in a transaction you commit (always on staging and prod).
    pub fn claude_commits_itself(&self) -> bool { self.auto_commit() && !matches!(self.env, Env::Staging | Env::Prod) }
    pub fn subtitle(&self) -> String {
        let at = match &self.ssh { Some(s) => format!("{} via {}", self.host, s.host), None => format!("{}:{}", self.host, self.port()) };
        format!("{} · {} · {}", self.engine.label(), at, self.env.label())
    }
}
