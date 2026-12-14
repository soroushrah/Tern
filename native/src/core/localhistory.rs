//! Local History (JetBrains): every save of a file, and every change Tern notices on disk (Claude, git, another app),
//! keeps a copy of the file in Tern's own folder, on the machine that has the project: per project, one copy per
//! content (deduplicated by hash), compressed, kept 30 days and at most 100 MB per project (the oldest go first).
//! Big moments get a label ("Before Replace in Files", "Before Claude's edit"). Works for files without git too.
//!
//! The window lists a file's versions, shows one against the current text and puts one back; for a project on another
//! machine all of this runs there (`host_call`), only the list and the chosen text come back.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How long versions are kept, and how much a project may keep.
pub const KEEP_MS: u64 = 30 * 86_400_000;
pub const MAX_BYTES: u64 = 100 << 20;
/// Files larger than this are not kept (a log, a dump).
pub const MAX_FILE: usize = 2 << 20;
/// Folders whose files are not kept (build output, dependencies, git itself).
const SKIP: &[&str] = &[".git", "node_modules", "target", "vendor", "dist", "build", ".next", ".gradle", "Pods", "DerivedData", ".venv", "__pycache__", ".cache", ".idea", ".build"];

/// One kept version of a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// the file (its path on the machine that has it)
    #[serde(rename = "p")] pub path: String,
    /// when (ms since 1970)
    #[serde(rename = "t")] pub time: u64,
    /// its text's hash (the name of its copy)
    #[serde(rename = "h")] pub hash: String,
    /// what made it: "Saved", "Changed on disk", "Reverted", …
    #[serde(rename = "s")] pub source: String,
    /// a big moment's label ("Before Replace in Files")
    #[serde(rename = "l", default, skip_serializing_if = "String::is_empty")] pub label: String,
    /// its size in bytes
    #[serde(rename = "n", default)] pub size: u64,
}
impl Entry { pub fn id(&self) -> String { format!("{}-{}", self.time, &self.hash[..12.min(self.hash.len())]) } }

/// Where Tern keeps the copies on this machine (next to its saved state; tests: their own folder).
pub fn base_dir() -> PathBuf {
    if let Ok(d) = std::env::var("TERN_HISTORY_DIR") { return d.into() }
    if cfg!(test) { return std::env::temp_dir().join(format!("tern-test-history-{}", std::process::id())) }
    super::store::state_path().parent().map(|p| p.join("history")).unwrap_or_else(|| PathBuf::from("history"))
}

/// The project a file belongs to here: the git repository it is in, else the watched project folder that holds it,
/// else its own folder.
pub fn project_of(path: &str) -> String {
    let p = Path::new(path);
    let mut d = p.parent();
    while let Some(x) = d { if x.join(".git").exists() { return x.to_string_lossy().to_string() } d = x.parent(); }
    let mut d = p.parent(); let mut best = None;
    while let Some(x) = d { let s = x.to_string_lossy().to_string(); if super::fswatch::watching(&s) { best = Some(s); } d = x.parent(); }
    best.unwrap_or_else(|| p.parent().map(|x| x.to_string_lossy().to_string()).unwrap_or_default())
}
fn bucket(project: &str) -> PathBuf {
    use sha2::Digest;
    let h = hex::encode(sha2::Sha256::digest(project.as_bytes()));
    base_dir().join(&h[..16])
}
fn hash_of(text: &str) -> String { use sha2::Digest; hex::encode(sha2::Sha256::digest(text.as_bytes()))[..32].to_string() }

/// One writer at a time on this machine (the index is appended and rewritten).
static LOCK: Mutex<()> = Mutex::new(());
/// When each project was last pruned (ms).
static PRUNED: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

fn read_index(dir: &Path) -> Vec<Entry> {
    std::fs::read_to_string(dir.join("index.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
fn write_index(dir: &Path, es: &[Entry]) -> Result<(), String> {
    let tmp = dir.join("index.jsonl.tmp");
    let mut s = String::new(); for e in es { s.push_str(&serde_json::to_string(e).unwrap_or_default()); s.push('\n'); }
    std::fs::write(&tmp, s).map_err(|e| e.to_string())?; std::fs::rename(&tmp, dir.join("index.jsonl")).map_err(|e| e.to_string())
}

/// Whether a file is one Local History keeps (text, not too large, not in build or dependency folders).
pub fn keeps(path: &str) -> bool {
    if path.split('/').any(|seg| SKIP.contains(&seg)) { return false }
    let base = base_dir(); if Path::new(path).starts_with(&base) { return false }
    !path.ends_with('~') && !path.ends_with(".swp") && !path.ends_with(".tmp") && !path.ends_with(".DS_Store")
}

/// Keep this version of a file (`text`: what to keep; None: the file as it is on disk). False when nothing was kept:
/// the same text as its last version (a label still marks the moment), or a file Local History does not keep.
pub fn snapshot_here(path: &str, text: Option<&str>, source: &str, label: &str) -> Result<bool, String> {
    if !keeps(path) { return Ok(false) }
    let owned;
    let text = match text { Some(t) => t, None => {
        let Ok(m) = std::fs::metadata(path) else { return Ok(false) };
        if !m.is_file() || m.len() as usize > MAX_FILE { return Ok(false) }
        let Ok(b) = std::fs::read(path) else { return Ok(false) };
        if b.contains(&0) { return Ok(false) }
        match String::from_utf8(b) { Ok(s) => { owned = s; &owned } Err(_) => return Ok(false) }
    } };
    if text.len() > MAX_FILE { return Ok(false) }
    let project = project_of(path);
    let dir = bucket(&project);
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    std::fs::create_dir_all(dir.join("blobs")).map_err(|e| e.to_string())?;
    if !dir.join("project.txt").exists() { let _ = std::fs::write(dir.join("project.txt"), &project); }
    let h = hash_of(text);
    let idx = read_index(&dir);
    let last = idx.iter().rev().find(|e| e.path == path);
    // the same text again: nothing new (a label is kept as its own row, it marks a moment)
    if last.is_some_and(|e| e.hash == h) && label.is_empty() { return Ok(false) }
    let blob = dir.join("blobs").join(format!("{h}.gz"));
    if !blob.exists() {
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        gz.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
        let bytes = gz.finish().map_err(|e| e.to_string())?;
        let tmp = blob.with_extension("tmp"); std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?; std::fs::rename(&tmp, &blob).map_err(|e| e.to_string())?;
    }
    // two versions in the same millisecond keep their order
    let t = now_ms().max(idx.last().map(|e| e.time + 1).unwrap_or(0));
    let e = Entry { path: path.to_string(), time: t, hash: h, source: source.to_string(), label: label.to_string(), size: text.len() as u64 };
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("index.jsonl")).map_err(|e| e.to_string())?;
    f.write_all(format!("{}\n", serde_json::to_string(&e).unwrap_or_default()).as_bytes()).map_err(|e| e.to_string())?;
    drop(f);
    // pruned now and then (not at every save)
    let due = { let mut g = PRUNED.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); let last = m.get(&project).copied().unwrap_or(0); if t.saturating_sub(last) > 10 * 60_000 { m.insert(project.clone(), t); true } else { false } };
    if due { let _ = prune_dir(&dir, t, KEEP_MS, MAX_BYTES); }
    Ok(true)
}

/// Drop versions older than `keep` and, while the copies take more than `max` bytes, the oldest; then the copies no
/// version uses. How many versions went.
pub fn prune_dir(dir: &Path, now: u64, keep: u64, max: u64) -> Result<usize, String> {
    let mut idx = read_index(dir);
    let before = idx.len();
    idx.retain(|e| now.saturating_sub(e.time) <= keep);
    let size_of = |h: &str| std::fs::metadata(dir.join("blobs").join(format!("{h}.gz"))).map(|m| m.len()).unwrap_or(0);
    let mut sizes: HashMap<String, u64> = HashMap::new();
    for e in &idx { sizes.entry(e.hash.clone()).or_insert_with(|| size_of(&e.hash)); }
    let mut total: u64 = sizes.values().sum();
    // oldest first, each copy counted until its last user goes
    let mut users: HashMap<String, usize> = HashMap::new(); for e in &idx { *users.entry(e.hash.clone()).or_default() += 1; }
    let mut cut = 0;
    while total > max && cut < idx.len() {
        let h = idx[cut].hash.clone(); let n = users.get_mut(&h).unwrap(); *n -= 1;
        if *n == 0 { total = total.saturating_sub(sizes.get(&h).copied().unwrap_or(0)); }
        cut += 1;
    }
    idx.drain(..cut);
    if idx.len() != before { write_index(dir, &idx)?; }
    let used: std::collections::HashSet<String> = idx.iter().map(|e| format!("{}.gz", e.hash)).collect();
    if let Ok(rd) = std::fs::read_dir(dir.join("blobs")) { for f in rd.flatten() { let n = f.file_name().to_string_lossy().to_string(); if !used.contains(&n) { let _ = std::fs::remove_file(f.path()); } } }
    Ok(before - idx.len())
}

/// A file's versions here, newest first.
pub fn list_here(path: &str) -> Vec<Entry> {
    let dir = bucket(&project_of(path));
    let mut v: Vec<Entry> = read_index(&dir).into_iter().filter(|e| e.path == path).collect();
    v.reverse(); v
}
/// The text of one version (`id` from `Entry::id`).
pub fn text_here(path: &str, id: &str) -> Result<String, String> {
    let dir = bucket(&project_of(path));
    let e = read_index(&dir).into_iter().find(|e| e.path == path && e.id() == id).ok_or("That version is no longer kept")?;
    let f = std::fs::File::open(dir.join("blobs").join(format!("{}.gz", e.hash))).map_err(|_| "That version is no longer kept".to_string())?;
    let mut s = String::new(); flate2::read::GzDecoder::new(f).read_to_string(&mut s).map_err(|e| e.to_string())?;
    Ok(s)
}

// ------------------------------------------------------------------------------------ changes noticed on the disk

/// Files changed on disk in a watched project (core/fswatch.rs): each is kept as it is now, in the background, one at
/// a time (a save Tern itself made was kept first and is not kept twice).
pub fn noticed(_root: &str, paths: &[String]) {
    if paths.is_empty() || std::env::var("TERN_NO_HISTORY").is_ok() { return }
    let ps: Vec<String> = paths.iter().filter(|p| keeps(p)).take(500).cloned().collect();
    if ps.is_empty() { return }
    queue(Job::Disk(ps));
}
enum Job { Disk(Vec<String>), One(String, Option<String>, String, String), Done(std::sync::mpsc::Sender<()>) }
static TX: Mutex<Option<std::sync::mpsc::Sender<Job>>> = Mutex::new(None);
fn queue(j: Job) {
    let mut g = TX.lock().unwrap();
    let tx = g.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new().name("tern-local-history".into()).spawn(move || {
            for j in rx { match j {
                Job::Disk(ps) => for p in ps { if Path::new(&p).is_file() { let _ = snapshot_here(&p, None, "Changed on disk", ""); } },
                Job::One(p, t, s, l) => { let _ = snapshot_here(&p, t.as_deref(), &s, &l); }
                Job::Done(tx) => { let _ = tx.send(()); }
            } }
        }).ok();
        tx
    });
    let _ = tx.send(j);
}
/// Keep a version in the background, in order with the changes noticed (a save is kept before the watcher sees it).
pub fn snapshot_later(path: &str, text: Option<String>, source: &str, label: &str) { queue(Job::One(path.to_string(), text, source.to_string(), label.to_string())); }
/// Wait until what was handed to the background so far is kept (tests).
pub fn flush() { let (tx, rx) = std::sync::mpsc::channel(); queue(Job::Done(tx)); let _ = rx.recv_timeout(std::time::Duration::from_secs(20)); }

/// Claude is about to change a file (its Edit / Write tool, from Claude's stream-json): the file as it is now is kept
/// with the label "Before Claude's edit". `root` maps Claude's paths of a project on another machine back to its
/// tern:// paths (the copy is made there).
pub fn claude_line(line: &str, root: &str) {
    if !line.contains("\"tool_use\"") || !(line.contains("\"Edit\"") || line.contains("\"Write\"") || line.contains("\"MultiEdit\"") || line.contains("\"NotebookEdit\"")) { return }
    let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { return };
    if v["type"] != "assistant" { return }
    for c in v["message"]["content"].as_array().into_iter().flatten() {
        if c["type"] != "tool_use" || !["Edit", "Write", "MultiEdit", "NotebookEdit"].contains(&c["name"].as_str().unwrap_or("")) { continue }
        let Some(fp) = c["input"]["file_path"].as_str().or(c["input"]["notebook_path"].as_str()) else { continue };
        let path = match crate::core::remote::split(root) { Some((id, _)) => crate::core::remote::join(id, fp), None => fp.to_string() };
        label(&path, "Before Claude's edit");
    }
}

// ------------------------------------------------------------------------------------- the window's side (any thread)

pub const HOST_CALLS: &[&str] = &["local_history"];
pub fn host_call(a: &serde_json::Value) -> Result<serde_json::Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or_default().to_string();
    let path = s("path");
    Ok(match a["op"].as_str().unwrap_or("") {
        "list" => serde_json::to_value(list_here(&path)).unwrap_or_default(),
        "text" => serde_json::Value::String(text_here(&path, &s("id"))?),
        "put" => serde_json::Value::Bool(snapshot_here(&path, a["text"].as_str(), &s("source"), &s("label"))?),
        o => return Err(format!("Tern on the other machine does not know \"local_history {o}\" (update both to the same version)")),
    })
}
/// A file's versions, where the file is (waits: never on the window's thread).
pub fn list(path: &str) -> Result<Vec<Entry>, String> {
    if crate::core::remote::is_remote(path) { let v = crate::core::remote::call(path, "local_history", serde_json::json!({"op": "list", "path": path}))?; return serde_json::from_value(v).map_err(|e| e.to_string()) }
    Ok(list_here(path))
}
pub fn text(path: &str, id: &str) -> Result<String, String> {
    if crate::core::remote::is_remote(path) { return crate::core::remote::call(path, "local_history", serde_json::json!({"op": "text", "path": path, "id": id})).map(|v| v.as_str().unwrap_or_default().to_string()) }
    text_here(path, id)
}
/// Keep a version where the file is (`text` None: the file as it is there), in the background.
pub fn put(path: &str, text: Option<String>, source: &str, label: &str) {
    if crate::core::remote::is_remote(path) {
        let (p, s, l) = (path.to_string(), source.to_string(), label.to_string());
        std::thread::spawn(move || { let _ = crate::core::remote::call(&p, "local_history", serde_json::json!({"op": "put", "path": p, "text": text, "source": s, "label": l})); });
        return
    }
    snapshot_later(path, text, source, label);
}
/// Mark a big moment: the file as it is now, labelled.
pub fn label(path: &str, label: &str) { put(path, None, "Label", label) }

#[cfg(test)]
mod tests {
    use super::*;
    fn proj(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-lh-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(d.join(".git")).unwrap(); d }

    #[test]
    fn versions_are_kept_once_per_text_newest_first() {
        let d = proj("keep"); let f = d.join("a.txt"); let p = f.to_string_lossy().to_string();
        std::fs::write(&f, "one\n").unwrap();
        assert!(snapshot_here(&p, None, "Saved", "").unwrap());
        assert!(!snapshot_here(&p, Some("one\n"), "Changed on disk", "").unwrap(), "the same text is not kept twice");
        assert!(snapshot_here(&p, Some("two\n"), "Saved", "").unwrap());
        assert!(snapshot_here(&p, Some("two\n"), "Label", "Before Replace in Files").unwrap(), "a label marks the moment even with the same text");
        let l = list_here(&p);
        assert_eq!(l.iter().map(|e| (e.source.as_str(), e.label.as_str())).collect::<Vec<_>>(), vec![("Label", "Before Replace in Files"), ("Saved", ""), ("Saved", "")]);
        assert_eq!(text_here(&p, &l[2].id()).unwrap(), "one\n");
        assert_eq!(text_here(&p, &l[0].id()).unwrap(), "two\n");
        // one compressed copy per text
        let blobs = std::fs::read_dir(bucket(&project_of(&p)).join("blobs")).unwrap().count();
        assert_eq!(blobs, 2);
        // files it does not keep
        assert!(!snapshot_here(&d.join("node_modules/x.js").to_string_lossy(), Some("x"), "Saved", "").unwrap());
        assert!(!snapshot_here(&d.join(".git/index").to_string_lossy(), Some("x"), "Saved", "").unwrap());
        std::fs::write(d.join("bin.dat"), [0u8, 1, 2]).unwrap();
        assert!(!snapshot_here(&d.join("bin.dat").to_string_lossy(), None, "Changed on disk", "").unwrap(), "not text");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn old_versions_and_too_much_are_pruned_oldest_first() {
        let d = proj("prune"); let p = d.join("a.txt").to_string_lossy().to_string();
        for i in 0..5 { snapshot_here(&p, Some(&format!("version {i}\n{}", "x".repeat(2000 * (i + 1)))), "Saved", "").unwrap(); }
        let dir = bucket(&project_of(&p));
        let now = list_here(&p)[0].time;
        // nothing is old yet, and everything fits
        assert_eq!(prune_dir(&dir, now, KEEP_MS, MAX_BYTES).unwrap(), 0);
        // 31 days later all of it is old
        assert_eq!(prune_dir(&dir, now + 31 * 86_400_000, KEEP_MS, MAX_BYTES).unwrap(), 5);
        assert!(list_here(&p).is_empty()); assert_eq!(std::fs::read_dir(dir.join("blobs")).unwrap().count(), 0, "copies no version uses are gone");
        // a size cap: the oldest go until it fits
        for i in 0..5 { snapshot_here(&p, Some(&format!("{i}{}", (0..4000).map(|j| ((j * 7 + i * 13) % 26) as u8 as char).map(|c| (b'a' + c as u8) as char).collect::<String>())), "Saved", "").unwrap(); }
        let sizes: u64 = std::fs::read_dir(dir.join("blobs")).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum();
        let now = list_here(&p)[0].time;
        prune_dir(&dir, now, KEEP_MS, sizes / 2).unwrap();
        let left = list_here(&p);
        assert!(!left.is_empty() && left.len() < 5, "{}", left.len());
        assert!(left[0].time == now, "the newest stays");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn changes_noticed_on_disk_are_kept_in_the_background() {
        let d = proj("disk"); let f = d.join("b.txt"); let p = f.to_string_lossy().to_string();
        std::fs::write(&f, "first\n").unwrap();
        snapshot_later(&p, Some("first\n".into()), "Saved", "");
        noticed(&d.to_string_lossy(), &[p.clone()]);
        std::fs::write(&f, "by claude\n").unwrap();
        noticed(&d.to_string_lossy(), &[p.clone(), d.join("node_modules/y.js").to_string_lossy().to_string()]);
        flush();
        let l = list_here(&p);
        assert_eq!(l.iter().map(|e| e.source.as_str()).collect::<Vec<_>>(), vec!["Changed on disk", "Saved"], "the save first, the same text not twice, then Claude's change");
        assert_eq!(text_here(&p, &l[0].id()).unwrap(), "by claude\n");
        // Claude's Edit tool: the file before it is labelled
        let line = serde_json::json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Edit", "input": {"file_path": p, "old_string": "a", "new_string": "b"}}]}}).to_string();
        claude_line(&line, &d.to_string_lossy());
        flush();
        assert_eq!(list_here(&p)[0].label, "Before Claude's edit");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_file_without_git_has_its_own_history() {
        let d = std::env::temp_dir().join(format!("tern-lh-nogit-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let p = d.join("notes.md").to_string_lossy().to_string();
        snapshot_here(&p, Some("a"), "Saved", "").unwrap(); snapshot_here(&p, Some("b"), "Saved", "").unwrap();
        assert_eq!(list_here(&p).len(), 2);
        assert_eq!(project_of(&p), d.to_string_lossy());
        let _ = std::fs::remove_dir_all(&d);
    }
}
