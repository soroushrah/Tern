//! Local History: every save of a file, and every change Tern notices on disk (Claude, git, another app),
//! keeps a copy of the file in Tern's own folder, on the machine that has the project: per project, one copy per
//! content (deduplicated by hash), compressed, kept 30 days and at most 100 MB per project (the oldest go first).
//! Big moments get a label ("Before Replace in Files", "Before Claude's edit"). Works for files without git too.
//!
//! (0.9.1 review) Never kept: secrets and logs (`.env*`, `*.key`, `*.pem`, `id_*`, `*.log`), files under `storage/`,
//! `logs/`, `tmp/`, dependency, build and cache folders; a change on disk of a file listed in `.gitignore` only when the
//! file was saved in Tern before (you work on it). A file changed on disk again and again is kept at most once per
//! `DISK_EVERY` (its last state then). Over 100 MB the oldest go at once. The index is kept in memory per project
//! (read once; a write appends one line).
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
/// Folders whose files are not kept (build output, dependencies, caches, logs, uploads, git itself).
const SKIP: &[&str] = &[".git", "node_modules", "target", "vendor", "dist", "build", ".next", ".nuxt", ".gradle", "Pods", "DerivedData", ".venv", "venv", "__pycache__", ".cache", "cache", ".idea", ".build",
    "storage", "logs", "log", "tmp", "temp", ".pytest_cache", ".mypy_cache", ".ruff_cache", ".tox", "coverage", ".turbo", ".parcel-cache", ".svelte-kit", "bower_components", ".terraform"];
/// (0.9.1 review) A file changed on disk is kept at most once in this long (a file written again and again: its
/// state at the end of each period).
pub const DISK_EVERY: std::time::Duration = std::time::Duration::from_secs(30);
#[cfg(test)] pub static TEST_DISK_EVERY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
fn disk_every() -> std::time::Duration {
    #[cfg(test)] { let ms = TEST_DISK_EVERY_MS.load(std::sync::atomic::Ordering::Relaxed); if ms > 0 { return std::time::Duration::from_millis(ms) } }
    DISK_EVERY
}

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

/// (0.9.1 review) A project's index in memory: read from disk once (again only when the file was changed by another
/// Tern on this machine: its length is not what this one wrote), then appended to.
struct Idx { entries: Vec<Entry>, sizes: HashMap<String, u64>, users: HashMap<String, usize>, total: u64, file_len: u64 }
static IDX: Mutex<Option<HashMap<PathBuf, Idx>>> = Mutex::new(None);
/// Tests: how often each project's index was read from disk; a smaller cap for one project.
#[cfg(test)] static LOADS: std::sync::LazyLock<Mutex<HashMap<PathBuf, usize>>> = std::sync::LazyLock::new(Default::default);
#[cfg(test)] static TEST_MAX: Mutex<Option<(PathBuf, u64)>> = Mutex::new(None);
fn max_bytes(dir: &Path) -> u64 {
    #[cfg(test)] { if let Some((d, n)) = TEST_MAX.lock().unwrap().as_ref() { if d == dir { return *n } } }
    let _ = dir; MAX_BYTES
}
fn index_len(dir: &Path) -> u64 { std::fs::metadata(dir.join("index.jsonl")).map(|m| m.len()).unwrap_or(0) }
fn blob_size(dir: &Path, h: &str) -> u64 { std::fs::metadata(dir.join("blobs").join(format!("{h}.gz"))).map(|m| m.len()).unwrap_or(0) }
impl Idx {
    fn load(dir: &Path) -> Idx {
        #[cfg(test)] { *LOADS.lock().unwrap().entry(dir.to_path_buf()).or_default() += 1; }
        let len = index_len(dir);
        let entries = read_index(dir);
        let mut i = Idx { entries: vec![], sizes: HashMap::new(), users: HashMap::new(), total: 0, file_len: len };
        for e in entries { i.add(dir, e, None); }
        i
    }
    fn add(&mut self, dir: &Path, e: Entry, size: Option<u64>) {
        if !self.sizes.contains_key(&e.hash) { let n = size.unwrap_or_else(|| blob_size(dir, &e.hash)); self.sizes.insert(e.hash.clone(), n); self.total += n; }
        *self.users.entry(e.hash.clone()).or_default() += 1;
        self.entries.push(e);
    }
    /// Drop versions older than `keep` and the oldest while the copies take more than `max`; the copies no version
    /// uses any more are deleted. How many versions went.
    fn prune(&mut self, dir: &Path, now: u64, keep: u64, max: u64) -> Result<usize, String> {
        let mut cut = 0;
        while cut < self.entries.len() && (now.saturating_sub(self.entries[cut].time) > keep || self.total > max) {
            let h = self.entries[cut].hash.clone();
            if let Some(n) = self.users.get_mut(&h) { *n -= 1; if *n == 0 { self.users.remove(&h); self.total = self.total.saturating_sub(self.sizes.remove(&h).unwrap_or(0)); let _ = std::fs::remove_file(dir.join("blobs").join(format!("{h}.gz"))); } }
            cut += 1;
        }
        if cut > 0 { self.entries.drain(..cut); write_index(dir, &self.entries)?; self.file_len = index_len(dir); }
        Ok(cut)
    }
}
/// The project's index, read once (or again when another Tern changed it).
fn with_idx<R>(dir: &Path, f: impl FnOnce(&mut Idx) -> R) -> R {
    let mut g = IDX.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.get_or_insert_with(HashMap::new);
    let len = index_len(dir);
    let fresh = m.get(dir).is_some_and(|i| i.file_len == len);
    if !fresh { m.insert(dir.to_path_buf(), Idx::load(dir)); }
    if m.len() > 64 { let keep = dir.to_path_buf(); m.retain(|k, _| *k == keep); }
    f(m.get_mut(dir).unwrap())
}

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

fn read_index(dir: &Path) -> Vec<Entry> {
    std::fs::read_to_string(dir.join("index.jsonl")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect()
}
fn write_index(dir: &Path, es: &[Entry]) -> Result<(), String> {
    let tmp = dir.join("index.jsonl.tmp");
    let mut s = String::new(); for e in es { s.push_str(&serde_json::to_string(e).unwrap_or_default()); s.push('\n'); }
    std::fs::write(&tmp, s).map_err(|e| e.to_string())?; std::fs::rename(&tmp, dir.join("index.jsonl")).map_err(|e| e.to_string())
}

/// Whether a file is one Local History keeps: not in build, dependency, cache, log or upload folders, not a secret
/// (`.env*`, keys, certificates) or a log, not an editor's temporary file.
pub fn keeps(path: &str) -> bool { keeps_in(&project_of(path), path) }
/// The same, with the project's folder known. Only the part of the path inside the project counts: a project that is
/// itself under a folder named `tmp`, `logs`, `storage` or `build` (`/tmp/shop`, `~/build/app`) keeps its history.
pub fn keeps_in(root: &str, path: &str) -> bool {
    let rel = Path::new(path).strip_prefix(root).ok().map(|r| r.to_string_lossy().to_string()).unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path).to_string());
    if rel.split('/').any(|seg| SKIP.contains(&seg)) { return false }
    let base = base_dir(); if Path::new(path).starts_with(&base) { return false }
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if secret_or_log(&name) { return false }
    !name.ends_with('~') && !name.ends_with(".swp") && !name.ends_with(".tmp") && name != ".ds_store"
}
/// (0.9.1 review) A file name that holds secrets or is a log: never copied anywhere by Tern.
pub fn secret_or_log(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.starts_with(".env") || n.strip_prefix("id_").is_some_and(|k| ["rsa", "dsa", "ecdsa", "ed25519"].iter().any(|x| k.starts_with(x))) || n.ends_with(".log") || n.contains(".log.")
        || [".key", ".pem", ".p12", ".pfx", ".keystore", ".jks", ".kdbx", ".ovpn"].iter().any(|x| n.ends_with(x))
        || matches!(n.as_str(), "credentials" | "credentials.json" | ".netrc" | ".pgpass" | ".npmrc" | ".pypirc" | "auth.json" | "secrets.yml" | "secrets.yaml" | "master.key")
}

/// (0.9.1 review) Whether `.gitignore` files (from `root` down to the file's folder, the deepest deciding, and
/// `.git/info/exclude`) leave the file out. Each folder's rules are read once and again when the file changes.
pub fn gitignored(root: &str, path: &str) -> bool {
    use ignore::Match;
    let (root, p) = (Path::new(root), Path::new(path));
    if !p.starts_with(root) { return false }
    let mut d = p.parent();
    while let Some(dir) = d {
        if let Some(gi) = ignore_of(dir, dir == root) {
            match gi.matched_path_or_any_parents(p, false) { Match::Ignore(_) => return true, Match::Whitelist(_) => return false, Match::None => {} }
        }
        if dir == root { break }
        d = dir.parent();
    }
    false
}
fn ignore_of(dir: &Path, top: bool) -> Option<std::sync::Arc<ignore::gitignore::Gitignore>> {
    type Cache = HashMap<PathBuf, (Option<std::time::SystemTime>, Option<std::sync::Arc<ignore::gitignore::Gitignore>>)>;
    static C: Mutex<Option<Cache>> = Mutex::new(None);
    let f = dir.join(".gitignore"); let x = dir.join(".git/info/exclude");
    let stamp = [&f, &x].iter().filter_map(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()).max();
    if let Some((s, gi)) = C.lock().unwrap().as_ref().and_then(|m| m.get(dir).cloned()) { if s == stamp { return gi } }
    let gi = stamp.and_then(|_| {
        let mut b = ignore::gitignore::GitignoreBuilder::new(dir);
        if f.is_file() { b.add(&f); }
        if top && x.is_file() { b.add(&x); }
        b.build().ok().map(std::sync::Arc::new)
    });
    let mut g = C.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); if m.len() > 4096 { m.clear(); }
    m.insert(dir.to_path_buf(), (stamp, gi.clone()));
    gi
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
    with_idx(&dir, |idx| -> Result<bool, String> {
        let last = idx.entries.iter().rev().find(|e| e.path == path);
        // the same text again: nothing new (a label is kept as its own row, it marks a moment)
        if last.is_some_and(|e| e.hash == h) && label.is_empty() { return Ok(false) }
        let blob = dir.join("blobs").join(format!("{h}.gz"));
        let mut size = None;
        if !blob.exists() {
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
            gz.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
            let bytes = gz.finish().map_err(|e| e.to_string())?;
            size = Some(bytes.len() as u64);
            let tmp = blob.with_extension("tmp"); std::fs::write(&tmp, bytes).map_err(|e| e.to_string())?; std::fs::rename(&tmp, &blob).map_err(|e| e.to_string())?;
        }
        // two versions in the same millisecond keep their order
        let t = now_ms().max(idx.entries.last().map(|e| e.time + 1).unwrap_or(0));
        let e = Entry { path: path.to_string(), time: t, hash: h, source: source.to_string(), label: label.to_string(), size: text.len() as u64 };
        let line = format!("{}\n", serde_json::to_string(&e).unwrap_or_default());
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join("index.jsonl")).map_err(|e| e.to_string())?;
        f.write_all(line.as_bytes()).map_err(|e| e.to_string())?;
        drop(f);
        idx.file_len += line.len() as u64;
        idx.add(&dir, e, size);
        // over the cap: the oldest go now; old ones now and then (not at every save)
        let max = max_bytes(&dir);
        let due = idx.total > max || { let mut g = PRUNED.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); let last = m.get(&project).copied().unwrap_or(0); if t.saturating_sub(last) > 10 * 60_000 { m.insert(project.clone(), t); true } else { false } };
        if due { let _ = idx.prune(&dir, t, KEEP_MS, max); }
        Ok(true)
    })
}

/// Whether a file's history has a version saved in Tern (you work on it: its changes on disk are kept too, even when
/// `.gitignore` lists it).
fn saved_in_tern(path: &str) -> bool {
    let dir = bucket(&project_of(path));
    if !dir.join("index.jsonl").exists() { return false }
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    with_idx(&dir, |i| i.entries.iter().any(|e| e.path == path && e.source == "Saved"))
}

/// Drop versions older than `keep` and, while the copies take more than `max` bytes, the oldest; then the copies no
/// version uses. How many versions went.
pub fn prune_dir(dir: &Path, now: u64, keep: u64, max: u64) -> Result<usize, String> {
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let n = with_idx(dir, |i| i.prune(dir, now, keep, max))?;
    let used: std::collections::HashSet<String> = with_idx(dir, |i| i.users.keys().map(|h| format!("{h}.gz")).collect());
    if let Ok(rd) = std::fs::read_dir(dir.join("blobs")) { for f in rd.flatten() { let n = f.file_name().to_string_lossy().to_string(); if !used.contains(&n) && n.ends_with(".gz") { let _ = std::fs::remove_file(f.path()); } } }
    Ok(n)
}

/// A file's versions here, newest first.
pub fn list_here(path: &str) -> Vec<Entry> {
    let dir = bucket(&project_of(path));
    let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v: Vec<Entry> = with_idx(&dir, |i| i.entries.iter().filter(|e| e.path == path).cloned().collect());
    v.reverse(); v
}
/// The text of one version (`id` from `Entry::id`).
pub fn text_here(path: &str, id: &str) -> Result<String, String> {
    let dir = bucket(&project_of(path));
    let e = { let _one = LOCK.lock().unwrap_or_else(|e| e.into_inner()); with_idx(&dir, |i| i.entries.iter().find(|e| e.path == path && e.id() == id).cloned()) }.ok_or("That version is no longer kept")?;
    let f = std::fs::File::open(dir.join("blobs").join(format!("{}.gz", e.hash))).map_err(|_| "That version is no longer kept".to_string())?;
    let mut s = String::new(); flate2::read::GzDecoder::new(f).read_to_string(&mut s).map_err(|e| e.to_string())?;
    Ok(s)
}

// ------------------------------------------------------------------------------------ changes noticed on the disk

/// Files changed on disk in a watched project (core/fswatch.rs): each is kept as it is now, in the background, one at
/// a time (a save Tern itself made was kept first and is not kept twice). Not kept: what `keeps` leaves out, and files
/// `.gitignore` lists unless saved in Tern before; a file changed again within `DISK_EVERY` is kept once at the end
/// of that time (its state then).
pub fn noticed(root: &str, paths: &[String]) {
    if paths.is_empty() || std::env::var("TERN_NO_HISTORY").is_ok() { return }
    let ps: Vec<String> = paths.iter().filter(|p| keeps_in(root, p)).take(500).cloned().collect();
    if ps.is_empty() { return }
    queue(Job::Disk(root.to_string(), ps));
}
enum Job { Disk(String, Vec<String>), One(String, Option<String>, String, String), Done(std::sync::mpsc::Sender<()>) }
static TX: Mutex<Option<std::sync::mpsc::Sender<Job>>> = Mutex::new(None);
/// The background worker's state: when each file changed on disk was last kept, and the files waiting for their
/// period to end (with their project folder).
#[derive(Default)]
struct Disk { kept: HashMap<String, std::time::Instant>, waiting: HashMap<String, (std::time::Instant, String)> }
impl Disk {
    fn changed(&mut self, root: &str, p: &str) {
        if !Path::new(p).is_file() { return }
        if gitignored(root, p) && !saved_in_tern(p) { return }
        let now = std::time::Instant::now();
        match self.kept.get(p) {
            Some(t) if now.duration_since(*t) < disk_every() => { let due = *t + disk_every(); self.waiting.entry(p.to_string()).or_insert((due, root.to_string())); }
            _ => self.keep(p, now),
        }
    }
    fn keep(&mut self, p: &str, now: std::time::Instant) {
        // (0.11.0) read once the file stops changing: a program still writing it (a truncate, then the text) is never
        // kept half written or empty
        let Some(text) = stable_text(p) else { return };
        if snapshot_here(p, Some(&text), "Changed on disk", "").unwrap_or(false) { self.kept.insert(p.to_string(), now); }
        if self.kept.len() > 10_000 { let every = disk_every(); self.kept.retain(|_, t| now.duration_since(*t) < every); }
    }
    /// The files whose period ended: kept as they are now.
    fn due(&mut self) {
        let now = std::time::Instant::now();
        let ready: Vec<String> = self.waiting.iter().filter(|(_, (t, _))| *t <= now).map(|(p, _)| p.clone()).collect();
        for p in ready { self.waiting.remove(&p); if Path::new(&p).is_file() { self.keep(&p, now); } }
    }
    fn wait(&self) -> std::time::Duration { self.waiting.values().map(|(t, _)| t.saturating_duration_since(std::time::Instant::now())).min().unwrap_or(std::time::Duration::from_secs(3600)) }
}
/// A file's text once it holds still: read, and read again while its size or time changes (5 tries, 30 ms apart).
fn stable_text(p: &str) -> Option<String> {
    let stamp = || std::fs::metadata(p).ok().map(|m| (m.len(), m.modified().ok()));
    let mut before = stamp()?;
    for _ in 0..5 {
        let text = std::fs::read_to_string(p).ok()?;
        std::thread::sleep(std::time::Duration::from_millis(30));
        let after = stamp()?;
        // an empty file is often one being written (emptied first): it must hold still longer
        if after == before && after.0 == text.len() as u64 && !text.is_empty() { return Some(text) }
        if after == before && text.is_empty() { std::thread::sleep(std::time::Duration::from_millis(300)); if stamp()? == after { return Some(text) } }
        before = after;
    }
    std::fs::read_to_string(p).ok()
}
fn queue(j: Job) {
    let mut g = TX.lock().unwrap();
    let tx = g.get_or_insert_with(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Job>();
        std::thread::Builder::new().name("tern-local-history".into()).spawn(move || {
            let mut disk = Disk::default();
            loop {
                let j = match rx.recv_timeout(disk.wait()) { Ok(j) => Some(j), Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None, Err(_) => return };
                match j {
                    Some(Job::Disk(root, ps)) => for p in ps { disk.changed(&root, &p); },
                    Some(Job::One(p, t, s, l)) => { let _ = snapshot_here(&p, t.as_deref(), &s, &l); }
                    Some(Job::Done(tx)) => { let _ = tx.send(()); }
                    None => {}
                }
                disk.due();
            }
        }).ok();
        tx
    });
    let _ = tx.send(j);
}
/// Keep a version in the background, in order with the changes noticed (a save is kept before the watcher sees it).
pub fn snapshot_later(path: &str, text: Option<String>, source: &str, label: &str) { queue(Job::One(path.to_string(), text, source.to_string(), label.to_string())); }
/// A saved text kept in pieces; one too large to be kept makes no copy.
pub fn snapshot_rope(path: &str, text: &ropey::Rope, source: &str) { if text.len() <= MAX_FILE { snapshot_later(path, Some(text.to_string()), source, ""); } }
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

    /// (0.11.0) A file another program is still writing (emptied, then written) is read once it holds still, never
    /// kept empty or half written (this test failed in CI on a busy runner before).
    #[test]
    fn a_file_still_being_written_is_read_once_it_holds_still() {
        let d = proj("still"); let f = d.join("c.txt");
        std::fs::write(&f, "old\n").unwrap();
        let f2 = f.clone();
        let w = std::thread::spawn(move || { use std::io::Write; let mut h = std::fs::File::create(&f2).unwrap(); std::thread::sleep(std::time::Duration::from_millis(60)); h.write_all(b"full text\n").unwrap(); });
        std::thread::sleep(std::time::Duration::from_millis(15));
        let got = stable_text(&f.to_string_lossy());
        w.join().unwrap();
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(got.as_deref(), Some("full text\n"));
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

    /// (0.9.1 review) Secrets, logs, uploads and caches are never copied; a gitignored file changed on disk is kept
    /// only when it was saved in Tern before.
    #[test]
    fn secrets_logs_and_gitignored_files_are_not_kept() {
        let d = proj("secrets");
        for f in [".env", ".env.local", "app.log", "storage/logs/laravel.log", "storage/app/upload.txt", "logs/today.txt", "tmp/x.txt", "id_rsa", "id_ed25519.pub", "server.key", "cert.pem", "bootstrap/cache/config.php", "a.log.1"] {
            let p = d.join(f).to_string_lossy().to_string();
            assert!(!keeps(&p), "{f}");
            assert!(!snapshot_here(&p, Some("SECRET=1"), "Saved", "").unwrap(), "{f}");
        }
        assert!(keeps(&d.join("src/env.ts").to_string_lossy()) && keeps(&d.join("logo.svg").to_string_lossy()) && keeps(&d.join("catalog.php").to_string_lossy()));
        // a project that is itself inside a folder named tmp / logs / build keeps its history (Linux: /tmp/…)
        assert!(keeps_in("/tmp/logs/build/shop", "/tmp/logs/build/shop/src/app.rs") && !keeps_in("/tmp/shop", "/tmp/shop/storage/logs/x.txt"));
        // .gitignore: a generated file changed on disk is not kept; once saved in Tern, its changes are
        std::fs::write(d.join(".gitignore"), "*.generated\n/out-dir/\n").unwrap();
        std::fs::create_dir_all(d.join("sub/out-dir")).unwrap();
        let g = d.join("a.generated"); let gp = g.to_string_lossy().to_string();
        let root = d.to_string_lossy().to_string();
        assert!(gitignored(&root, &gp)); assert!(!gitignored(&root, &d.join("out-dir2.txt").to_string_lossy()));
        std::fs::create_dir_all(d.join("out-dir")).unwrap(); assert!(gitignored(&root, &d.join("out-dir/x.txt").to_string_lossy()), "a file in an ignored folder");
        std::fs::write(d.join("sub/.gitignore"), "!keep.generated\n").unwrap();
        assert!(!gitignored(&root, &d.join("sub/keep.generated").to_string_lossy()), "a deeper .gitignore decides");
        std::fs::write(&g, "v1\n").unwrap();
        noticed(&root, &[gp.clone()]); flush();
        assert!(list_here(&gp).is_empty(), "gitignored, changed on disk: not kept");
        assert!(snapshot_here(&gp, Some("mine\n"), "Saved", "").unwrap(), "saved in Tern: kept");
        std::fs::write(&g, "v2\n").unwrap();
        noticed(&root, &[gp.clone()]); flush();
        assert_eq!(list_here(&gp).len(), 2, "you work on it: its changes on disk are kept too");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// (0.9.1 review) A file written on disk again and again is kept once per period, its last state at the end; over
    /// the cap the oldest go at once (not 10 minutes later); the index is read once, then appended to.
    #[test]
    fn disk_changes_are_rate_limited_and_the_cap_prunes_at_once() {
        TEST_DISK_EVERY_MS.store(400, std::sync::atomic::Ordering::Relaxed);
        let d = proj("rate"); let f = d.join("busy.txt"); let p = f.to_string_lossy().to_string(); let root = d.to_string_lossy().to_string();
        std::fs::write(&f, "write 0\n").unwrap(); noticed(&root, &[p.clone()]); flush();
        for i in 1..6 { std::fs::write(&f, format!("write {i}\n")).unwrap(); noticed(&root, &[p.clone()]); }
        flush();
        assert_eq!(list_here(&p).len(), 1, "the first change kept, the others wait");
        std::thread::sleep(std::time::Duration::from_millis(700)); flush();
        let l = list_here(&p);
        assert_eq!(l.len(), 2, "{l:?}");
        assert_eq!(text_here(&p, &l[0].id()).unwrap(), "write 5\n", "the last state at the end of the period");
        // the index was read from disk once for all of this
        let dir = bucket(&project_of(&p));
        assert_eq!(LOADS.lock().unwrap().get(&dir).copied(), Some(1));
        // another Tern on this Mac wrote to it: read again
        let other = Entry { path: p.clone(), time: now_ms() + 10, hash: l[0].hash.clone(), source: "Saved".into(), label: "other".into(), size: 8 };
        std::fs::OpenOptions::new().append(true).open(dir.join("index.jsonl")).unwrap().write_all(format!("{}\n", serde_json::to_string(&other).unwrap()).as_bytes()).unwrap();
        assert_eq!(list_here(&p)[0].label, "other");
        // a small cap for this project: the oldest go as soon as a save passes it
        *TEST_MAX.lock().unwrap() = Some((dir.clone(), 6_000));
        let q = d.join("big.txt").to_string_lossy().to_string();
        // (text that does not compress: a little random generator)
        let mut x: u64 = 0x9e3779b97f4a7c15;
        for _ in 0..6 { let t: String = (0..4000).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (b'a' + (x % 26) as u8) as char }).collect(); snapshot_here(&q, Some(&t), "Saved", "").unwrap(); }
        let total: u64 = std::fs::read_dir(dir.join("blobs")).unwrap().flatten().map(|f| f.metadata().unwrap().len()).sum();
        assert!(total <= 6_000 + 3_000, "pruned at once: {total}");
        assert!(list_here(&q).len() < 6 && !list_here(&q).is_empty());
        *TEST_MAX.lock().unwrap() = None;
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
