//! A database connection as you set it up (the password is in the Keychain, never here).
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Engine { #[default] Mariadb, Mysql, Postgres, Oracle }
impl Engine {
    pub fn label(self) -> &'static str { match self { Engine::Mariadb => "MariaDB", Engine::Mysql => "MySQL", Engine::Postgres => "PostgreSQL", Engine::Oracle => "Oracle" } }
    pub fn default_port(self) -> u16 { match self { Engine::Mariadb | Engine::Mysql => 3306, Engine::Postgres => 5432, Engine::Oracle => 1521 } }
    /// Ready in this version (the rest are on the way).
    pub fn ready(self) -> bool { matches!(self, Engine::Mariadb | Engine::Mysql) }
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
pub struct Allow { pub schema: bool, pub read: bool, pub write: bool, pub ddl: bool }
impl Default for Allow { fn default() -> Self { Allow { schema: true, read: false, write: false, ddl: false } } }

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
}
impl DbConn {
    pub fn port(&self) -> u16 { if self.port == 0 { self.engine.default_port() } else { self.port } }
    pub fn auto_commit(&self) -> bool { self.auto_commit.unwrap_or(self.env.auto_commit()) }
    /// Claude's writes here run in a transaction you commit (always on staging and prod).
    pub fn claude_commits_itself(&self) -> bool { self.auto_commit() && !matches!(self.env, Env::Staging | Env::Prod) }
    pub fn subtitle(&self) -> String {
        let at = match &self.ssh { Some(s) => format!("{} via {}", self.host, s.host), None => format!("{}:{}", self.host, self.port()) };
        format!("{} · {} · {}", self.engine.label(), at, self.env.label())
    }
}
