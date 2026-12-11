//! Where database connections are kept: on the Mac that owns the folder, in one file shared by all of its Tern windows
//! (`~/.tern/native/databases.json`). Each folder's connections and SQL consoles are kept by its path, plus the ones
//! shown in every project. Project tabs do not own them, so closing a project, a second window or an update never loses
//! them. A remote project's connections are kept on the other Mac (read and written through Tern's link), so they are
//! there when you sit at that Mac too. Passwords are never here: they are in the Keychain of the Mac that connects.
use super::config::DbConn;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A console as it is kept between runs of Tern (its SQL, where it runs, its commit mode).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SavedConsole { pub conn: String, #[serde(default)] pub db: String, pub title: String, #[serde(default)] pub sql: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub auto: Option<bool> }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderDbs { #[serde(default)] pub dbs: Vec<DbConn>, #[serde(default, skip_serializing_if = "Vec::is_empty")] pub consoles: Vec<SavedConsole> }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DbStore { #[serde(default)] pub folders: BTreeMap<String, FolderDbs>, #[serde(default)] pub global: Vec<DbConn> }

fn norm(p: &str) -> String { let t = p.trim_end_matches('/'); if t.is_empty() { "/".into() } else { t.to_string() } }

impl DbStore {
    pub fn folder(&self, root: &str) -> FolderDbs { self.folders.get(&norm(root)).cloned().unwrap_or_default() }
    /// The folder's own connections, then the ones shown in every project.
    pub fn conns(&self, root: &str) -> Vec<DbConn> {
        let mut v = self.folder(root).dbs;
        for g in &self.global { if !v.iter().any(|c| c.id == g.id) { let mut g = g.clone(); g.global = true; v.push(g); } }
        v
    }
    /// The folder a path is in (the longest kept folder that contains it) and its connections: for Claude's tools,
    /// which run in a project folder or below it.
    pub fn conns_under(&self, path: &str) -> (String, Vec<DbConn>) {
        let p = norm(path);
        let root = self.folders.keys().filter(|r| p == **r || p.starts_with(&format!("{r}/"))).max_by_key(|r| r.len()).cloned().unwrap_or(p.clone());
        let c = self.conns(&root);
        (root, c)
    }
    /// Keep a connection: in a folder, or shown in every project (`folder` None). An earlier copy of it goes away.
    pub fn put(&mut self, folder: Option<&str>, mut c: DbConn) {
        self.remove(&c.id);
        c.session = None; c.schema = None;
        match folder { Some(f) => { c.global = false; self.folders.entry(norm(f)).or_default().dbs.push(c) } None => { c.global = true; self.global.push(c) } }
    }
    pub fn remove(&mut self, id: &str) {
        self.global.retain(|c| c.id != id);
        for f in self.folders.values_mut() { f.dbs.retain(|c| c.id != id); }
        self.folders.retain(|_, f| !f.dbs.is_empty() || !f.consoles.is_empty());
    }
    pub fn set_consoles(&mut self, folder: &str, consoles: Vec<SavedConsole>) {
        let f = self.folders.entry(norm(folder)).or_default(); f.consoles = consoles;
        self.folders.retain(|_, f| !f.dbs.is_empty() || !f.consoles.is_empty());
    }
}

/// The file: next to Tern's state (every window of this Mac shares it; a test's state file has its own).
/// Tests: the store of the "other Mac" running in the same process.
pub static PATH_OVERRIDE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
pub fn path() -> PathBuf {
    if let Some(p) = PATH_OVERRIDE.lock().unwrap().clone() { return p }
    let s = crate::core::store::state_path();
    let stem = s.file_stem().map(|x| x.to_string_lossy().to_string()).unwrap_or_default();
    if stem == "state" || stem.starts_with("state-") { s.with_file_name("databases.json") } else { s.with_file_name(format!("{stem}.databases.json")) }
}
pub fn load() -> DbStore { load_at(&path()) }
pub fn load_at(p: &std::path::Path) -> DbStore { std::fs::read_to_string(p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
pub fn modified_at(p: &std::path::Path) -> Option<std::time::SystemTime> { std::fs::metadata(p).and_then(|m| m.modified()).ok() }

/// Change the store (read, change, write) with the file locked: two Tern windows never overwrite each other.
pub fn update<T>(f: impl FnOnce(&mut DbStore) -> T) -> Result<T, String> { update_at(&path(), f) }
pub fn update_at<T>(p: &std::path::Path, f: impl FnOnce(&mut DbStore) -> T) -> Result<T, String> {
    let p = p.to_path_buf();
    if let Some(d) = p.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(p.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut s = load_at(&p);
    let r = f(&mut s);
    let tmp = p.with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(&s).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
    let _ = lock.unlock();
    Ok(r)
}

/// One change: {"op": "put", "conn", "folder"?} / {"op": "remove", "id"} / {"op": "consoles", "folder", "consoles"}.
pub fn apply(s: &mut DbStore, a: &serde_json::Value) -> Result<(), String> {
    match a["op"].as_str().unwrap_or("get") {
        "put" => { let c: DbConn = serde_json::from_value(a["conn"].clone()).map_err(|e| e.to_string())?; s.put(a["folder"].as_str(), c); }
        "remove" => s.remove(a["id"].as_str().unwrap_or("")),
        "consoles" => { let c: Vec<SavedConsole> = serde_json::from_value(a["consoles"].clone()).map_err(|e| e.to_string())?; s.set_consoles(a["folder"].as_str().unwrap_or(""), c); }
        _ => {}
    }
    Ok(())
}
/// The other Mac asks (Op::Call "dbstore"): a change (if any), then the whole store back.
pub fn host_call(a: &serde_json::Value) -> Result<serde_json::Value, String> {
    if a["op"].as_str().is_some_and(|o| o != "get") { update(|s| apply(s, a))??; }
    serde_json::to_value(load()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn c(id: &str) -> DbConn { serde_json::from_value(serde_json::json!({"id": id, "name": id, "host": "h", "user": "u"})).unwrap() }
    #[test]
    fn connections_belong_to_folders_and_global_ones_show_everywhere() {
        let mut s = DbStore::default();
        s.put(Some("/code/shop/"), c("a")); s.put(None, c("g"));
        assert_eq!(s.conns("/code/shop").iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["a", "g"]);
        assert_eq!(s.conns("/code/other").iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["g"], "another folder sees the global one only");
        assert_eq!(s.conns_under("/code/shop/api/src").0, "/code/shop", "Claude in a subfolder finds the project's");
        s.put(None, c("a"));
        assert!(s.folder("/code/shop").dbs.is_empty() && s.global.len() == 2, "moved, never twice");
        s.remove("a"); assert_eq!(s.global.len(), 1);
    }
}
