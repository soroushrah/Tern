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
pub struct SavedConsole { /** (0.12.0) its tab's id, kept (a window of its own holding it opens again with it) */ #[serde(default, skip_serializing_if = "String::is_empty")] pub id: String, pub conn: String, #[serde(default)] pub db: String, pub title: String, #[serde(default)] pub sql: String, #[serde(default, skip_serializing_if = "Option::is_none")] pub auto: Option<bool> }

/// A web page kept in the web panel's list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Bookmark { pub id: String, pub name: String, pub url: String }

/// What Claude may do with Docker: see (containers, logs, inspect) and change (exec, start, stop, restart, remove):
/// 0 off, 1 ask each time, 2 without asking.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct DockerAllow { #[serde(default = "yes")] pub read: bool, #[serde(default = "ask")] pub change: u8 }
impl Default for DockerAllow { fn default() -> Self { DockerAllow { read: true, change: 1 } } }
fn yes() -> bool { true } fn ask() -> u8 { 1 }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FolderDbs { #[serde(default)] pub dbs: Vec<DbConn>, #[serde(default, skip_serializing_if = "Vec::is_empty")] pub consoles: Vec<SavedConsole>, #[serde(default, skip_serializing_if = "Vec::is_empty")] pub bookmarks: Vec<Bookmark> }

/// Everything kept per Mac for its folders and for every project: database connections and consoles, web bookmarks,
/// Docker servers.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DbStore {
    #[serde(default)] pub folders: BTreeMap<String, FolderDbs>, #[serde(default)] pub global: Vec<DbConn>,
    #[serde(default)] pub bookmarks: Vec<Bookmark>, #[serde(default)] pub docker: Vec<crate::core::docker::DockerServer>,
    #[serde(default, rename = "dockerAllow")] pub docker_allow: DockerAllow,
}

fn norm(p: &str) -> String { let t = p.trim_end_matches('/'); if t.is_empty() { "/".into() } else { t.to_string() } }

impl DbStore {
    /// (0.9.6) The folder (project) a connection was added to; None: a global one, or not here.
    pub fn folder_of(&self, id: &str) -> Option<String> { self.folders.iter().find(|(_, f)| f.dbs.iter().any(|c| c.id == id)).map(|(r, _)| r.clone()) }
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
    /// (0.11.1) A project folder that moved (renamed, or the repository cloned again elsewhere): its connections, consoles
    /// and bookmarks were kept under its old path. The one folder kept here that is gone from disk and has the same name
    /// is it (two or more: not guessed).
    pub fn moved_from(&self, root: &str) -> Option<String> {
        let root = norm(root);
        if self.folders.contains_key(&root) || root == "/" { return None }
        let name = root.rsplit('/').next().unwrap_or("");
        let found: Vec<&String> = self.folders.keys().filter(|k| k.starts_with('/') && k.rsplit('/').next() == Some(name) && !std::path::Path::new(k.as_str()).exists()).collect();
        (found.len() == 1).then(|| found[0].clone())
    }
    /// Its connections, consoles and bookmarks follow the folder to its new path.
    pub fn rekey(&mut self, old: &str, new: &str) { if let Some(f) = self.folders.remove(&norm(old)) { self.folders.insert(norm(new), f); } }
    /// Keep a connection: in a folder, or shown in every project (`folder` None). An earlier copy of it goes away.
    pub fn put(&mut self, folder: Option<&str>, mut c: DbConn) {
        self.remove(&c.id);
        c.session = None; c.schema = None;
        match folder { Some(f) => { c.global = false; self.folders.entry(norm(f)).or_default().dbs.push(c) } None => { c.global = true; self.global.push(c) } }
    }
    pub fn remove(&mut self, id: &str) {
        self.global.retain(|c| c.id != id);
        for f in self.folders.values_mut() { f.dbs.retain(|c| c.id != id); }
        self.folders.retain(|_, f| !f.dbs.is_empty() || !f.consoles.is_empty() || !f.bookmarks.is_empty());
    }
    pub fn set_consoles(&mut self, folder: &str, consoles: Vec<SavedConsole>) {
        let f = self.folders.entry(norm(folder)).or_default(); f.consoles = consoles;
        self.folders.retain(|_, f| !f.dbs.is_empty() || !f.consoles.is_empty() || !f.bookmarks.is_empty());
    }
    /// A folder's bookmarks, then the ones shown in every project (marked by `global`).
    pub fn bookmarks(&self, root: &str) -> Vec<(Bookmark, bool)> {
        let mut v: Vec<(Bookmark, bool)> = self.folder(root).bookmarks.into_iter().map(|b| (b, false)).collect();
        v.extend(self.bookmarks.iter().cloned().map(|b| (b, true)));
        v
    }
    /// Keep a bookmark in a folder or in every project (`folder` None), in place if it is there already.
    pub fn put_bookmark(&mut self, folder: Option<&str>, b: Bookmark) {
        let at = |v: &Vec<Bookmark>| v.iter().position(|x| x.id == b.id);
        let here = match folder { Some(f) => self.folders.get(&norm(f)).and_then(|x| at(&x.bookmarks)), None => at(&self.bookmarks) };
        if let Some(i) = here { match folder { Some(f) => self.folders.get_mut(&norm(f)).unwrap().bookmarks[i] = b, None => self.bookmarks[i] = b } return }
        self.remove_bookmark(&b.id);
        match folder { Some(f) => self.folders.entry(norm(f)).or_default().bookmarks.push(b), None => self.bookmarks.push(b) }
    }
    pub fn remove_bookmark(&mut self, id: &str) {
        self.bookmarks.retain(|b| b.id != id);
        for f in self.folders.values_mut() { f.bookmarks.retain(|b| b.id != id); }
        self.folders.retain(|_, f| !f.dbs.is_empty() || !f.consoles.is_empty() || !f.bookmarks.is_empty());
    }
    /// Move a bookmark before another (dragging in the list); both in the same list.
    pub fn move_bookmark(&mut self, id: &str, before: &str) {
        let lists: Vec<&mut Vec<Bookmark>> = std::iter::once(&mut self.bookmarks).chain(self.folders.values_mut().map(|f| &mut f.bookmarks)).collect();
        for v in lists { if let (Some(i), Some(j)) = (v.iter().position(|b| b.id == id), v.iter().position(|b| b.id == before)) { let b = v.remove(i); let j = if i < j { j - 1 } else { j }; v.insert(j, b); return } }
    }
}

/// The file: next to Tern's state (every window of this Mac shares it; a test's state file has its own).
/// Tests: the store of the "other Mac" running in the same process.
pub static PATH_OVERRIDE: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);
pub fn path() -> PathBuf {
    if let Some(p) = PATH_OVERRIDE.lock().unwrap().clone() { return p }
    crate::core::store::beside_state("databases.json")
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
    // (0.18.1) one that is there and does not read is never written over with an empty one
    let mut s = match std::fs::read(&p) {
        Ok(b) => match serde_json::from_slice::<DbStore>(&b) { Ok(s) => s, Err(_) => {
            let keep = p.with_file_name(format!("databases.unreadable-{}.json", crate::core::claude::now_ms())); std::fs::rename(&p, &keep).map_err(|e| e.to_string())?;
            return Err(format!("The saved connections could not be read. The file was kept: {}. Do this again to start a new one", keep.to_string_lossy()))
        } },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => DbStore::default(),
        Err(e) => return Err(format!("The saved connections cannot be read now ({e}): nothing was changed")),
    };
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
        "bm_put" => { let b: Bookmark = serde_json::from_value(a["bookmark"].clone()).map_err(|e| e.to_string())?; s.put_bookmark(a["folder"].as_str(), b); }
        "bm_remove" => s.remove_bookmark(a["id"].as_str().unwrap_or("")),
        "bm_move" => s.move_bookmark(a["id"].as_str().unwrap_or(""), a["before"].as_str().unwrap_or("")),
        "dk_put" => { let d: crate::core::docker::DockerServer = serde_json::from_value(a["server"].clone()).map_err(|e| e.to_string())?; s.docker.retain(|x| x.id != d.id); s.docker.push(d); }
        "dk_remove" => { let id = a["id"].as_str().unwrap_or(""); s.docker.retain(|x| x.id != id); }
        "dk_allow" => { s.docker_allow = serde_json::from_value(a["allow"].clone()).map_err(|e| e.to_string())?; }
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
    /// (0.18.1) A file that cannot be read is kept, never replaced by one with only the last change.
    #[test]
    fn an_unreadable_file_is_never_written_over() {
        let d = std::env::temp_dir().join(format!("tern-dbstore-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); let p = d.join("databases.json");
        std::fs::write(&p, "{ \"global\": [ cut").unwrap();
        let e = update_at(&p, |s| s.put(None, c("a"))).unwrap_err();
        let kept = std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()).find(|x| x.to_string_lossy().contains("unreadable")).unwrap();
        assert!(e.contains(&*kept.to_string_lossy())); assert_eq!(std::fs::read_to_string(&kept).unwrap(), "{ \"global\": [ cut");
        update_at(&p, |s| s.put(None, c("a"))).unwrap(); assert_eq!(load_at(&p).global.len(), 1);
        // there, but it cannot be read now (a folder in its place): nothing is done to it
        let q = d.join("other.json"); std::fs::create_dir_all(&q).unwrap(); assert!(update_at(&q, |s| s.put(None, c("a"))).unwrap_err().contains("nothing was changed")); assert!(q.is_dir());
        let _ = std::fs::remove_dir_all(&d);
    }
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
