//! Database tools: connections (direct or through SSH, passwords in the Keychain), browsing, queries with safety
//! rules, and the tools Claude uses (the same rules apply to it). MariaDB / MySQL now; PostgreSQL and Oracle next.
pub mod plan;
pub mod config;
pub mod driver;
pub mod keychain;
pub mod store;
pub mod pg;
pub mod ora;
pub mod mcp;
pub mod ops;
pub mod safety;
pub mod service;
pub mod tunnel;
pub mod found;
pub mod complete;
mod tests;
