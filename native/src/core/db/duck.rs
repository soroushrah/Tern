//! (0.14.0) DuckDB: a file on the machine that opens the connection; SQL over CSV, Parquet and JSON files too.
#![allow(dead_code)]
use super::config::DbConn;
#[allow(unused_imports)] use super::driver::{Canceller, Change, Col, Column, Describe, ForeignKey, Index, Rows, Search, TableInfo};
#[allow(unused_imports)] use super::safety::{Kind, Statement};

const NOT: &str = "Not built yet";

pub struct Duck {}
impl Duck {
    pub async fn connect(_cfg: &DbConn) -> Result<Duck, String> { Err(NOT.into()) }
    pub async fn databases(&mut self) -> Result<Vec<String>, String> { Err(NOT.into()) }
    pub async fn tables(&mut self, _db: &str) -> Result<Vec<TableInfo>, String> { Err(NOT.into()) }
    pub async fn describe(&mut self, _db: &str, _table: &str) -> Result<Describe, String> { Err(NOT.into()) }
    pub async fn routines(&mut self, _db: &str) -> Result<Vec<(String, String)>, String> { Ok(vec![]) }
    pub async fn run(&mut self, _sql: &str, _limit: usize, _timeout_s: u32) -> Result<Rows, String> { Err(NOT.into()) }
    pub async fn read(&mut self, _sql: &str, _limit: usize, _timeout_s: u32) -> Result<Rows, String> { Err(NOT.into()) }
    pub async fn page(&mut self, _db: &str, _table: &str, _filter: &str, _order: Option<(&str, bool)>, _offset: u64, _limit: usize) -> Result<Rows, String> { Err(NOT.into()) }
    pub async fn count(&mut self, _db: &str, _table: &str, _filter: &str) -> Result<u64, String> { Err(NOT.into()) }
    pub async fn rows_touched(&mut self, _sql: &str) -> Option<u64> { None }
    pub async fn exec(&mut self, _sql: &str) -> Result<(), String> { Err(NOT.into()) }
    pub async fn explain(&mut self, _sql: &str) -> Result<String, String> { Err(NOT.into()) }
    pub async fn begin(&mut self) -> Result<(), String> { Err(NOT.into()) }
    pub async fn end(&mut self, _keep: bool) -> Result<(), String> { Err(NOT.into()) }
    pub fn canceller(&self) -> Canceller { Canceller::None }
}
