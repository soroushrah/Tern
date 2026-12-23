//! Search Everywhere's lists of a project, kept where the project is (this Mac for a local project, the other machine
//! for a remote one): the file list, built once in the background and kept up to date by the file watcher
//! (core/fswatch.rs), and the symbols, built in the background when first asked for (never holding the file results
//! back). Both are freed when the project closes, or when no one searched it for a while. Ranking (nucleo, the matcher
//! Helix uses) runs here too: a device asks with the query and gets only the top rows.
// (the window's side, rank_any / start_any…, is used by the window only: Tern Server answers the device's calls)
#![cfg_attr(not(feature = "ui"), allow(dead_code))]
use nucleo_matcher::pattern::{Atom, AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, BinaryHeap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Folders never listed, anywhere in a project (version control, build output, caches; as JetBrains leaves them out).
pub const NEVER: [&str; 22] = [".git", ".hg", ".svn", "target", "dist", "build", "out", ".next", ".nuxt", ".svelte-kit", ".turbo", ".parcel-cache", ".cache", "coverage", ".idea", ".vscode-test", "__pycache__", ".pytest_cache", ".mypy_cache", ".gradle", "DerivedData", ".DS_Store"];
/// Folders never listed, by their place in the project (Laravel's caches, logs, uploaded files, and `public/storage`,
/// the link `php artisan storage:link` makes to storage/app/public). Gitignored, but searched by default (0.9.1):
/// these hold no code and can be huge.
pub const NEVER_AT: [&str; 5] = ["storage/framework", "bootstrap/cache", "storage/logs", "storage/app", "public/storage"];
/// (0.9.1 review) Files never listed: logs (`*.log`; often huge, and gitignored, so the 0.9.1 default would search them).
pub fn never_file(name: &str) -> bool { name == ".DS_Store" || name.ends_with(".log") }
/// The dependency folders of every language (Composer / Go / Bundler / a Cargo vendor, npm, Python's virtualenvs,
/// CocoaPods): listed only with "Include libraries" (JetBrains' Project and Libraries), .gitignore or not.
pub const LIBS: [&str; 5] = ["vendor", "node_modules", ".venv", "venv", "Pods"];

/// (0.9.1) What a search looks at: every file of the project, the ones .gitignore lists too (as JetBrains: component
/// packages installed into the project are found), but never the folders above; `libs`: with the dependency folders;
/// `gitignore`: Settings → Editor → "Skip files listed in .gitignore" (VS Code's way).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Scope { #[serde(default)] pub libs: bool, #[serde(default)] pub gitignore: bool }
static SKIP_GITIGNORED: AtomicBool = AtomicBool::new(false);
/// This machine's own "Skip files listed in .gitignore" (the window sets it from Settings): for what is asked without a
/// scope (an older device, ⌘B's fallback).
pub fn set_skip_gitignored(on: bool) { SKIP_GITIGNORED.store(on, Relaxed); }
impl Scope {
    /// The scope of a window here: Include libraries ticked or not, and Settings' choice.
    pub fn of(libs: bool) -> Scope { Scope { libs, gitignore: SKIP_GITIGNORED.load(Relaxed) } }
    /// What an older Tern's "Include vendor & ignored files" means now (asked by an older device, or no scope given):
    /// on, everything with the libraries; off, what it meant there: .gitignore respected (decided in the 0.9.1
    /// review: an older device that never offered "Skip files listed in .gitignore" keeps the results it always had,
    /// it never starts seeing gitignored files by itself; manual: search topic).
    pub fn of_old(include: bool) -> Scope { if include { Scope { libs: true, gitignore: false } } else { Scope { libs: false, gitignore: true } } }
    /// The old flag for an older Tern on the other machine: on whenever this scope would show ignored files.
    pub fn old_flag(&self) -> bool { !self.gitignore || self.libs }
    /// A call's scope: its own, or from the old flag.
    pub fn from_args(a: &Value) -> Scope { serde_json::from_value(a["scope"].clone()).unwrap_or_else(|_| Scope::of_old(a["include"].as_bool().unwrap_or(false))) }
    /// Whether a folder (`rel` to the project) is left out whatever .gitignore says.
    pub fn skips_dir(&self, name: &str, rel: &str) -> bool {
        NEVER.contains(&name) || (!self.libs && LIBS.contains(&name)) || NEVER_AT.iter().any(|n| rel == *n || rel.ends_with(&format!("/{n}")))
    }
    /// Whether a path (relative to the project) is in a folder left out.
    pub fn skips_path(&self, rel: &str) -> bool {
        let segs: Vec<&str> = rel.split('/').collect();
        let last = segs.len() - 1;
        never_file(segs[last]) || (0..segs.len()).any(|i| { let (name, upto) = (segs[i], segs[..=i].join("/")); (i < last || NEVER_AT.iter().any(|n| upto == *n || upto.ends_with(&format!("/{n}")))) && self.skips_dir(name, &upto) })
    }
}
/// (an older caller's "with ignored files" flag)
impl From<bool> for Scope { fn from(include: bool) -> Scope { Scope::of_old(include) } }
/// Whether a path (relative) is inside a dependency folder.
pub fn in_libs(rel: &str) -> bool { let mut it = rel.split('/').peekable(); while let Some(s) = it.next() { if it.peek().is_some() && LIBS.contains(&s) { return true } } false }

/// The walks that list a scope's files under `dir` (a folder of the project `root`): one; with .gitignore respected and
/// the libraries asked for, a second one for the library folders (.gitignore usually lists them).
pub fn walkers(dir: &std::path::Path, root: &str, sc: Scope, keep: impl Fn(&ignore::DirEntry) -> bool + Send + Sync + Clone + 'static) -> Vec<ignore::WalkBuilder> {
    // (the first of two walks leaves the library folders to the second one)
    let one = |respect: bool, only_libs: bool, no_libs: bool| {
        let mut b = ignore::WalkBuilder::new(dir);
        if !respect { b.standard_filters(false); }
        b.hidden(false);
        let (root, keep) = (root.trim_end_matches('/').to_string(), keep.clone());
        b.filter_entry(move |e| {
            let rel = e.path().to_str().and_then(|p| rel_of(&root, p)).unwrap_or("");
            let name = e.file_name().to_str().unwrap_or("");
            let is_dir = e.file_type().is_some_and(|t| t.is_dir());
            if !is_dir && never_file(name) { return false }
            // (public/storage is a link to a folder: left out as the folder would be)
            if (is_dir || e.path_is_symlink()) && e.depth() > 0 && (sc.skips_dir(name, rel) || (no_libs && is_dir && LIBS.contains(&name))) { return false }
            if only_libs && !is_dir && !in_libs(rel) { return false }
            keep(e)
        });
        b
    };
    if sc.gitignore && sc.libs { vec![one(true, false, true), one(false, true, false)] } else { vec![one(sc.gitignore, false, false)] }
}
/// The most files and symbols kept per project (memory stays bounded; the window says when a limit was reached).
/// (0.15.0) 200,000 files (was 1,000,000: about 90 MB, half of Tern's whole budget): past it the list is not kept and
/// each search reads the folder instead (`walk_rank`), so search stays complete with nothing kept.
pub const MAX_FILES: usize = 200_000;
/// (0.9.1 review) The most bytes of file names kept per project (gitignored files are listed now: a folder of
/// generated data must not take the memory of the machine the project is on). (0.15.0) 16 MB (was 96).
pub const MAX_NAME_BYTES: usize = 16 << 20;
pub const MAX_SYMS: usize = 4_000_000;
/// Files larger than this are not read for symbols (generated code, bundles).
const SYM_FILE_MAX: u64 = 512 * 1024;
/// A project no one searched for this long is forgotten (its lists rebuilt when searched again).
const IDLE: Duration = Duration::from_secs(15 * 60);
/// A batch of more changed paths than this is read as a new list (a checkout, an install).
const BATCH_MAX: usize = 1500;

/// A file's symbols, compact: their names in one text, each symbol 12 bytes (a few million stay small).
struct FileSyms { names: Box<str>, list: Box<[Sym]> }
#[derive(Clone, Copy)]
struct Sym { off: u32, len: u16, kind: u8, line: u32 }
impl FileSyms {
    fn name(&self, s: &Sym) -> &str { &self.names[s.off as usize..s.off as usize + s.len as usize] }
    fn len(&self) -> usize { self.list.len() }
    fn of(found: impl IntoIterator<Item = (String, u8, u32)>) -> Option<FileSyms> {
        let mut names = String::new(); let mut list = vec![];
        for (n, kind, line) in found { if n.len() > u16::MAX as usize || names.len() > u32::MAX as usize / 2 { continue } list.push(Sym { off: names.len() as u32, len: n.len() as u16, kind, line }); names.push_str(&n); }
        (!list.is_empty()).then(|| FileSyms { names: names.into_boxed_str(), list: list.into_boxed_slice() })
    }
}
#[derive(Default)]
struct Syms { by_file: BTreeMap<Box<str>, FileSyms>, count: usize, capped: bool }

pub struct Index {
    root: String,
    /// (review 0.15.0) the newest direct walk (`walk_rank`): an older one stops at its next file
    walk_gen: std::sync::atomic::AtomicU64,
    scope: Scope,
    /// relative paths, sorted (a folder's files are one range)
    files: RwLock<BTreeSet<Box<str>>>,
    files_ready: AtomicBool,
    files_capped: AtomicBool,
    error: Mutex<Option<String>>,
    building: AtomicBool,
    /// when the list was last read, and under which watcher (a watcher started since: changes may have been missed)
    built: Mutex<(Instant, Option<u64>)>,
    syms: RwLock<Syms>,
    /// 0 never asked for, 1 being read, 2 ready
    sym_state: AtomicU8,
    /// files changed while the symbols were being read (read again after)
    sym_dirty: Mutex<Vec<Box<str>>>,
    pending: Mutex<Vec<String>>,
    rescan: AtomicBool,
    updating: AtomicBool,
    used: Mutex<Instant>,
    /// a list that came from an older Tern (whole lists sent over): never read here
    foreign: bool,
    generation: AtomicU64,
    /// forgotten (the project closed, or no one searched it for a while): its threads end
    gone: AtomicBool,
}

type Key = (String, Scope);
static INDEXES: Mutex<Option<HashMap<Key, Arc<Index>>>> = Mutex::new(None);

fn from(s: &str) -> (std::ops::Bound<&str>, std::ops::Bound<&str>) { (std::ops::Bound::Included(s), std::ops::Bound::Unbounded) }
fn rel_of<'a>(root: &str, p: &'a str) -> Option<&'a str> { p.strip_prefix(root).map(|r| r.trim_start_matches('/')) }

impl Index {
    fn new(root: &str, scope: Scope, foreign: bool) -> Arc<Index> {
        Arc::new(Index { root: root.to_string(), walk_gen: Default::default(), scope, files: Default::default(), files_ready: AtomicBool::new(false), files_capped: AtomicBool::new(false), error: Mutex::new(None), building: AtomicBool::new(false),
            built: Mutex::new((Instant::now(), None)), syms: Default::default(), sym_state: AtomicU8::new(0), sym_dirty: Mutex::new(vec![]), pending: Mutex::new(vec![]), rescan: AtomicBool::new(false),
            updating: AtomicBool::new(false), used: Mutex::new(Instant::now()), foreign, generation: AtomicU64::new(0), gone: AtomicBool::new(false) })
    }
    pub fn ready(&self) -> bool { self.files_ready.load(Acquire) }
    /// Forgotten: a list being read stops, and whoever waits for it stops waiting.
    fn end(&self) { self.gone.store(true, Release); self.generation.fetch_add(1, AcqRel); }
    pub fn file_count(&self) -> usize { self.files.read().unwrap().len() }
    /// (0.15.0) About what the file list takes in memory: each path's bytes (as the allocator rounds them), its box, and
    /// the sorted tree's share (B-tree nodes hold 11 keys, about 2/3 full).
    pub fn mem_bytes(&self) -> usize { let f = self.files.read().unwrap(); f.iter().map(|p| p.len().div_ceil(16) * 16 + 16 + 8).sum() }

    /// Read the file list (again) in the background; the old list answers meanwhile.
    fn build(self: &Arc<Self>) {
        if self.foreign || self.building.swap(true, AcqRel) { return }
        let ix = self.clone();
        std::thread::Builder::new().name("tern-findex".into()).spawn(move || {
            // (0.15.0) in the background at low priority (the walker threads it starts take the same)
            low_priority();
            let generation = ix.generation.fetch_add(1, AcqRel) + 1;
            let wid = super::fswatch::watch_id(&ix.root);
            let t0 = Instant::now();
            let root = ix.root.clone();
            if !std::path::Path::new(&root).is_dir() {
                *ix.error.lock().unwrap() = Some(format!("{root} is not a folder here")); ix.files_ready.store(true, Release); ix.building.store(false, Release); return
            }
            let out: Arc<Mutex<Vec<Box<str>>>> = Arc::new(Mutex::new(Vec::new()));
            let capped = Arc::new(AtomicBool::new(false));
            let bytes = Arc::new(AtomicU64::new(0));
            let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).min(8);
            for mut w in walkers(std::path::Path::new(&root), &root, ix.scope, |_| true) { w.threads(threads).build_parallel().run(|| {
                let (out, capped, root, ix2, bytes) = (out.clone(), capped.clone(), root.clone(), ix.clone(), bytes.clone());
                // each walker thread's batch; what is left goes in when the thread is done (Drop)
                let mut mine = Flush { mine: Vec::with_capacity(1024), out: out.clone() };
                Box::new(move |e| {
                    use ignore::WalkState;
                    if ix2.generation.load(Acquire) != generation { return WalkState::Quit }
                    let Ok(e) = e else { return WalkState::Continue };
                    if e.file_type().is_some_and(|t| t.is_file()) {
                        if let Some(r) = e.path().to_str().and_then(|p| rel_of(&root, p)) { bytes.fetch_add(r.len() as u64, Relaxed); mine.mine.push(r.into()); }
                        if mine.mine.len() >= 1024 {
                            let mut o = out.lock().unwrap();
                            if o.len() >= MAX_FILES || bytes.load(Relaxed) as usize >= MAX_NAME_BYTES { capped.store(true, Release); return WalkState::Quit }
                            o.append(&mut mine.mine);
                        }
                    }
                    WalkState::Continue
                })
            }); }
            let list = std::mem::take(&mut *out.lock().unwrap());
            if ix.generation.load(Acquire) != generation { ix.building.store(false, Release); return }
            let set: BTreeSet<Box<str>> = list.into_iter().collect();
            let n = set.len();
            *ix.files.write().unwrap() = set;
            ix.files_capped.store(capped.load(Acquire) || n >= MAX_FILES || bytes.load(Relaxed) as usize >= MAX_NAME_BYTES, Release);
            *ix.error.lock().unwrap() = None;
            *ix.built.lock().unwrap() = (Instant::now(), wid);
            ix.files_ready.store(true, Release);
            ix.building.store(false, Release);
            log_time("files", &root, n, t0);
            // the symbols follow the new list (when they were asked for before)
            if ix.sym_state.load(Acquire) == 2 { ix.sym_state.store(1, Release); ix.build_syms_now(); }
            if !ix.pending.lock().unwrap().is_empty() || ix.rescan.load(Acquire) { ix.update_soon(); }
        }).ok();
    }

    /// The symbols, read in the background the first time they are asked for.
    fn want_syms(self: &Arc<Self>) {
        if self.foreign { return }
        if self.sym_state.compare_exchange(0, 1, AcqRel, Acquire).is_ok() {
            let ix = self.clone();
            std::thread::Builder::new().name("tern-symbols".into()).spawn(move || {
                // the file list first (the files' results never wait for the symbols); forgotten meanwhile: nothing
                while !ix.ready() { if ix.gone.load(Acquire) { return } std::thread::sleep(Duration::from_millis(20)); }
                ix.build_syms_now();
            }).ok();
        }
    }
    fn build_syms_now(self: &Arc<Self>) {
        let t0 = Instant::now();
        let generation = self.generation.load(Acquire);
        let mut list: Vec<Box<str>> = self.files.read().unwrap().iter().filter(|p| super::symscan::has_patterns(p)).cloned().collect();
        // the project's own files first, vendored ones after (when the limit is reached, it is reached in those)
        list.sort_by_key(|p| is_vendored(p));
        let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 6);
        let total = AtomicU64::new(0);
        let root = self.root.clone();
        let parts: Vec<BTreeMap<Box<str>, FileSyms>> = std::thread::scope(|s| {
            // each thread takes every n-th file, so all of them go through the list in its order
            let hs: Vec<_> = (0..threads).map(|k| { let (root, total, list) = (&root, &total, &list); s.spawn(move || {
                let mut m = BTreeMap::new();
                for rel in list.iter().skip(k).step_by(threads) {
                    if total.load(Relaxed) as usize >= MAX_SYMS { break }
                    if let Some(v) = read_syms(root, rel) { total.fetch_add(v.len() as u64, Relaxed); m.insert(rel.clone(), v); }
                }
                m
            }) }).collect();
            hs.into_iter().filter_map(|h| h.join().ok()).collect()
        });
        let mut t = Syms::default();
        for p in parts { for (k, v) in p { t.count += v.len(); t.by_file.insert(k, v); } }
        t.capped = t.count >= MAX_SYMS;
        let n = t.count;
        if self.generation.load(Acquire) == generation || self.sym_state.load(Acquire) != 2 { *self.syms.write().unwrap() = t; }
        self.sym_state.store(2, Release);
        log_time("symbols", &self.root, n, t0);
        // files changed while reading: read again
        let dirty = std::mem::take(&mut *self.sym_dirty.lock().unwrap());
        if !dirty.is_empty() { self.resym(&dirty); }
    }
    fn resym(&self, rels: &[Box<str>]) {
        let files = self.files.read().unwrap();
        let mut s = self.syms.write().unwrap();
        for rel in rels {
            if let Some(old) = s.by_file.remove(rel) { s.count -= old.len(); }
            if !files.contains(rel) { continue }
            if s.count >= MAX_SYMS { s.capped = true; continue }
            if let Some(v) = read_syms(&self.root, rel) { s.count += v.len(); s.by_file.insert(rel.clone(), v); }
        }
    }

    /// Changed paths (absolute): applied a moment later, in one batch.
    fn note(self: &Arc<Self>, paths: &[String], rescan: bool) {
        if rescan { self.rescan.store(true, Release); }
        { let mut p = self.pending.lock().unwrap(); p.extend(paths.iter().cloned()); if p.len() > BATCH_MAX * 2 { p.clear(); self.rescan.store(true, Release); } }
        self.update_soon();
    }
    fn update_soon(self: &Arc<Self>) {
        if self.updating.swap(true, AcqRel) { return }
        let ix = self.clone();
        std::thread::Builder::new().name("tern-findex-up".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_millis(120));
            // a list being read takes the changes when it is done
            if ix.building.load(Acquire) { ix.updating.store(false, Release); return }
            let paths = std::mem::take(&mut *ix.pending.lock().unwrap());
            let rescan = ix.rescan.swap(false, AcqRel);
            if rescan || paths.len() > BATCH_MAX { ix.build(); } else if !paths.is_empty() { ix.apply(&paths); }
            ix.updating.store(false, Release);
            if ix.pending.lock().unwrap().is_empty() && !ix.rescan.load(Acquire) { return }
            if ix.updating.swap(true, AcqRel) { return }
        }).ok();
    }
    /// Each changed path is looked at again: what is there now (a file, a folder with its files, nothing), walked from
    /// its nearest listed folder so that .gitignore and the folders never listed still count.
    fn apply(&self, paths: &[String]) {
        let mut rels: Vec<String> = vec![];
        for p in paths {
            let Some(rel) = rel_of(&self.root, p) else { continue };
            if rel.is_empty() || !p[self.root.len()..].starts_with('/') { continue }
            if self.scope.skips_path(rel) { continue }
            let name = rel.rsplit('/').next().unwrap_or(rel);
            // the rules of what is listed changed: read everything again
            if name == ".gitignore" || name == ".ignore" { self.rescan.store(true, Release); return }
            if !rels.iter().any(|r| r == rel) { rels.push(rel.to_string()); }
        }
        // a path inside another changed folder is covered by that folder's walk
        let mut sorted = rels.clone(); sorted.sort();
        let mut tops: Vec<String> = vec![];
        for r in sorted { if !tops.iter().any(|t| r.starts_with(&format!("{t}/"))) { tops.push(r); } }
        let mut sym_changed: Vec<Box<str>> = vec![];
        for rel in tops {
            let start = self.listed_ancestor(&rel);
            let (r1, root2) = (rel.clone(), self.root.clone());
            let base = if start.is_empty() { self.root.clone() } else { format!("{}/{start}", self.root) };
            let found: Vec<Box<str>> = walkers(std::path::Path::new(&base), &self.root, self.scope, move |e| {
                let Some(q) = e.path().to_str().and_then(|p| rel_of(&root2, p)) else { return false };
                q == r1 || r1.starts_with(&format!("{q}/")) || q.starts_with(&format!("{r1}/"))
            }).into_iter().flat_map(|w| w.build().flatten()).filter(|e| e.file_type().is_some_and(|t| t.is_file())).filter_map(|e| e.path().to_str().and_then(|p| rel_of(&self.root, p)).map(Box::from)).filter(|q: &Box<str>| **q == *rel || q.starts_with(&format!("{rel}/"))).collect();
            let mut f = self.files.write().unwrap();
            let under = format!("{rel}/");
            // (sorted: everything that starts with `rel` is one run; "a.py" and "a-b" sit among "a" and "a/…")
            let gone: Vec<Box<str>> = f.range::<str, _>(from(&rel)).take_while(|q| q.starts_with(rel.as_str())).filter(|q| &***q == rel.as_str() || q.starts_with(&under)).cloned().collect();
            for g in &gone { f.remove(g); sym_changed.push(g.clone()); }
            for n in found { if f.len() >= MAX_FILES { self.files_capped.store(true, Release); break } sym_changed.push(n.clone()); f.insert(n); }
        }
        if sym_changed.is_empty() { return }
        match self.sym_state.load(Acquire) {
            2 => self.resym(&sym_changed),
            1 => self.sym_dirty.lock().unwrap().extend(sym_changed),
            _ => {}
        }
    }
    /// The nearest folder above `rel` that the list has files in ("" = the project): the walk was allowed into it.
    fn listed_ancestor(&self, rel: &str) -> String {
        let f = self.files.read().unwrap();
        let mut cur = rel;
        while let Some((parent, _)) = cur.rsplit_once('/') {
            let pre = format!("{parent}/");
            if f.range::<str, _>(from(&pre)).next().is_some_and(|q| q.starts_with(&pre)) { return parent.to_string() }
            cur = parent;
        }
        String::new()
    }
}

struct Flush { mine: Vec<Box<str>>, out: Arc<Mutex<Vec<Box<str>>>> }
impl Drop for Flush { fn drop(&mut self) { if let Ok(mut o) = self.out.lock() { o.append(&mut self.mine); } } }

fn read_syms(root: &str, rel: &str) -> Option<FileSyms> {
    let p = format!("{root}/{rel}");
    let md = std::fs::metadata(&p).ok()?;
    if !md.is_file() || md.len() > SYM_FILE_MAX { return None }
    let text = std::fs::read_to_string(&p).ok()?;
    FileSyms::of(super::symscan::scan(rel, &text).into_iter().map(|f| (f.name, f.kind, f.line)))
}

fn log_time(what: &str, root: &str, n: usize, t0: Instant) {
    if std::env::var("TERN_FINDEX_LOG").is_ok() { eprintln!("findex: {what} of {root}: {n} in {:?}", t0.elapsed()); }
}

/// The lists of a project (made and read in the background the first time), for a scope (each its own list: the one
/// with the libraries is made the first time it is asked for).
pub fn get(root: &str, scope: impl Into<Scope>) -> Arc<Index> {
    let scope: Scope = scope.into();
    let root = root.trim_end_matches('/').to_string();
    let ix = {
        let mut g = INDEXES.lock().unwrap();
        let m = g.get_or_insert_with(HashMap::new);
        // projects no one searched for a while are forgotten (here, and every minute by the sweeper)
        m.retain(|_, ix| { let keep = ix.used.lock().unwrap().elapsed() < IDLE; if !keep { ix.end(); } keep });
        sweeper();
        m.entry((root.clone(), scope)).or_insert_with(|| Index::new(&root, scope, false)).clone()
    };
    *ix.used.lock().unwrap() = Instant::now();
    if ix.foreign { return ix }
    if !ix.ready() { ix.build(); return ix }
    // changes may have been missed: no watcher (rebuilt now and then), or a new one since the list was read
    let (at, wid) = *ix.built.lock().unwrap();
    let now = super::fswatch::watch_id(&ix.root);
    if (now.is_none() && at.elapsed() > Duration::from_secs(20)) || (now.is_some() && now != wid) { ix.build(); }
    ix
}
/// (0.15.0) A project is shown: its file list is read now, in the background at low priority, so Search Everywhere
/// answers at once (a project no one searches is still forgotten after a while; hidden projects are not read).
pub fn warm(root: &str) {
    let r = root.to_string();
    let _ = std::thread::Builder::new().name("tern-findex-warm".into()).spawn(move || { let _ = get(&r, Scope::of(false)); });
}
/// The calling thread works at low priority (background QoS on macOS, nice 10 on Linux): it never slows the user's own
/// work or the window.
pub fn low_priority() {
    #[cfg(target_os = "macos")]
    unsafe { libc::pthread_set_qos_class_self_np(libc::qos_class_t::QOS_CLASS_UTILITY, 0); }
    #[cfg(target_os = "linux")]
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10); } // (who 0 on Linux: the calling thread only)
}
/// (0.15.0) The best `n` files for a query read straight from the folder, nothing kept: while the list is first read
/// ("Indexing…" still finds files) and for a project past the list's limit (search stays complete).
fn walk_rank(ix: &Index, n: usize, m: &mut Matcher, pat: &Pattern, last: Option<&Atom>, qn: &str, b: &Boost, buf: &mut Vec<char>) -> Vec<Box<str>> {
    let mut top: Top<Box<str>> = Top::new(n);
    let root = ix.root.clone();
    // one direct walk per project at a time: a newer query (the next key typed) stops this one
    let me = ix.walk_gen.fetch_add(1, AcqRel) + 1;
    'all: for w in walkers(std::path::Path::new(&root), &root, ix.scope, |_| true) { for e in w.build().flatten() {
        if ix.gone.load(Acquire) || ix.walk_gen.load(Acquire) != me { break 'all }
        if !e.file_type().is_some_and(|t| t.is_file()) { continue }
        let Some(r) = e.path().to_str().and_then(|p| rel_of(&root, p)) else { continue };
        if let Some(s) = file_score(m, pat, last, qn, r, b, buf) { top.push(s, r.len(), r.into()); }
    } }
    top.into_sorted()
}
/// The project closed: its lists are freed.
pub fn forget(root: &str) {
    let root = root.trim_end_matches('/');
    let gone: Vec<Arc<Index>> = { let mut g = INDEXES.lock().unwrap(); match g.as_mut() { Some(m) => { let k: Vec<Key> = m.keys().filter(|k| k.0 == root).cloned().collect(); k.into_iter().filter_map(|k| m.remove(&k)).collect() } None => vec![] } };
    for ix in gone { ix.end(); }
}
/// Lists no one searched for a while are given back (also when no one searches again: memory is never kept for ever).
fn sweep() {
    let gone: Vec<Arc<Index>> = { let mut g = INDEXES.lock().unwrap(); match g.as_mut() { Some(m) => { let k: Vec<Key> = m.iter().filter(|(_, ix)| ix.used.lock().unwrap().elapsed() >= IDLE).map(|(k, _)| k.clone()).collect(); k.into_iter().filter_map(|k| m.remove(&k)).collect() } None => vec![] } };
    for ix in gone { ix.end(); }
    if let Some(m) = FOREIGN.lock().unwrap().as_mut() { m.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(120)); }
}
/// One thread, started the first time something is kept, gives back every minute what search and the language
/// features keep and no one used for a while (these lists, Replace in Files' undo).
pub(crate) fn sweeper() {
    static ON: std::sync::Once = std::sync::Once::new();
    ON.call_once(|| { let _ = std::thread::Builder::new().name("tern-search-sweep".into()).spawn(|| loop {
        std::thread::sleep(Duration::from_secs(60));
        sweep(); super::textfind::sweep();
    }); });
}
/// The watcher saw these paths change (called by core/fswatch.rs, with no lock of its own held).
pub fn changed(root: &str, paths: &[String], rescan: bool) {
    let list: Vec<Arc<Index>> = { let g = INDEXES.lock().unwrap(); match g.as_ref() { Some(m) => m.iter().filter(|(k, _)| k.0 == root).map(|(_, v)| v.clone()).collect(), None => vec![] } };
    for ix in list { if ix.ready() || ix.building.load(Acquire) { ix.note(paths, rescan); } }
}

/// What the window asks: the query, which tab, how many rows, and what to boost (paths relative to the project).
#[derive(serde::Deserialize, serde::Serialize, Default, Clone, Debug)]
pub struct Ask {
    #[serde(default)] pub q: String,
    #[serde(default)] pub tab: String,
    #[serde(default)] pub n: usize,
    #[serde(default)] pub open: Vec<String>,
    #[serde(default)] pub recent: Vec<String>,
    #[serde(default)] pub current: Option<String>,
}

/// `file:line` and `file:line:col` (as in PhpStorm and VS Code): the file part, and where to go.
pub fn split_line(q: &str) -> (&str, Option<u32>, Option<u32>) {
    let t = q.trim();
    let mut parts = t.rsplitn(3, ':');
    let a = parts.next().unwrap_or(""); let b = parts.next(); let c = parts.next();
    let num = |s: &str| (!s.is_empty() && s.len() < 9 && s.bytes().all(|x| x.is_ascii_digit())).then(|| s.parse::<u32>().ok()).flatten();
    match (num(a), b, c) {
        (Some(col), Some(b), Some(c)) if num(b).is_some() && !c.is_empty() => (c, num(b), Some(col)),
        (Some(line), Some(_), _) => { let file = &t[..t.len() - a.len() - 1]; if file.is_empty() { (t, None, None) } else { (file, Some(line), None) } }
        _ => (t, None, None),
    }
}

// Case-insensitive comparisons by characters (never byte slices of a name: `ü.txt`, `گزارش.md`, `ÜberController`; a
// byte slice cut inside a character crashed the ranking, and so the app)
fn fold(s: &str) -> impl Iterator<Item = char> + '_ { s.chars().flat_map(char::to_lowercase) }
fn eq_ci(a: &str, b: &str) -> bool { if a.is_ascii() && b.is_ascii() { a.eq_ignore_ascii_case(b) } else { fold(a).eq(fold(b)) } }
fn starts_ci(a: &str, b: &str) -> bool { let mut x = fold(a); fold(b).all(|c| x.next() == Some(c)) }
/// Where in `a` a case-insensitive `b` at its end starts (a byte offset on a character boundary), if it ends with it.
fn suffix_ci(a: &str, b: &str) -> Option<usize> {
    let want: Vec<char> = fold(b).collect();
    let mut k = want.len();
    if k == 0 { return Some(a.len()) }
    for (i, c) in a.char_indices().rev() {
        for l in c.to_lowercase().rev() { if k == 0 || want[k - 1] != l { return None } k -= 1; }
        if k == 0 { return Some(i) }
    }
    None
}
const VENDORED: [&str; 5] = ["vendor/", "node_modules/", "third_party/", "Pods/", ".venv/"];
const VENDORED_IN: [&str; 5] = ["/vendor/", "/node_modules/", "/third_party/", "/Pods/", "/.venv/"];
fn is_vendored(path: &str) -> bool { VENDORED.iter().any(|v| path.starts_with(v)) || VENDORED_IN.iter().any(|v| path.contains(v)) }

struct Boost<'a> { open: Vec<&'a str>, recent: Vec<&'a str>, dir: Option<&'a str> }

/// The rank of a file for a query (None: no match). Higher is better.
fn file_score(m: &mut Matcher, pat: &Pattern, last: Option<&Atom>, qn: &str, path: &str, b: &Boost, buf: &mut Vec<char>) -> Option<i64> {
    let mut s = if pat.atoms.is_empty() { 0 } else { pat.score(Utf32Str::new(path, buf), m)? as i64 };
    let name = path.rsplit('/').next().unwrap_or(path);
    if let Some(a) = last { if let Some(ns) = a.score(Utf32Str::new(name, buf), m) { s += ns as i64; } }
    if !qn.is_empty() {
        if eq_ci(path, qn) { s += 3000 } else if qn.contains('/') && suffix_ci(path, qn).is_some_and(|i| i > 0 && path.as_bytes()[i - 1] == b'/') { s += 2500 }
        if eq_ci(name, qn) { s += 2000 } else if starts_ci(name, qn) { s += 600 }
        else if let Some((stem, _)) = name.rsplit_once('.') { if eq_ci(stem, qn) { s += 1500 } }
        if is_vendored(path) && !VENDORED.iter().any(|v| qn.contains(v.trim_end_matches('/'))) { s -= 150 }
    }
    if b.open.contains(&path) { s += 400 }
    if let Some(i) = b.recent.iter().position(|r| *r == path) { s += 300 - (i.min(30) as i64) * 5 }
    if let Some(d) = b.dir { if path.rsplit_once('/').map(|x| x.0).unwrap_or("") == d { s += 150 } else if let Some(top) = d.split('/').next() { if !top.is_empty() && path.starts_with(&format!("{top}/")) { s += 40 } } }
    Some(s)
}
fn sym_score(m: &mut Matcher, pat: &Pattern, q: &str, name: &str, buf: &mut Vec<char>) -> Option<i64> {
    let mut s = pat.score(Utf32Str::new(name, buf), m)? as i64;
    if !q.is_empty() { if name == q { s += 2200 } else if eq_ci(name, &q.to_ascii_lowercase()) { s += 2000 } else if starts_ci(name, &q.to_ascii_lowercase()) { s += 500 } }
    Some(s - (name.len() as i64).min(60) / 4)
}

/// (0.9.1) Where the query's letters are in `hay`: character places (sorted), for the window to show them bold; none
/// without a query. Computed only for the rows sent.
fn hl_of(m: &mut Matcher, pat: &Pattern, hay: &str, buf: &mut Vec<char>) -> Vec<u32> {
    if pat.atoms.is_empty() { return vec![] }
    let mut idx = vec![];
    let u = Utf32Str::new(hay, buf);
    let bytes = matches!(u, Utf32Str::Ascii(_)) && !hay.is_ascii();
    if pat.indices(u, m, &mut idx).is_none() { return vec![] }
    idx.sort_unstable(); idx.dedup();
    if hay.is_ascii() { return idx }
    // (a name whose graphemes all start with ASCII letters: the matcher counted its bytes)
    if bytes { return hay.char_indices().enumerate().filter(|(_, (b, _))| idx.binary_search(&(*b as u32)).is_ok()).map(|(c, _)| c as u32).collect() }
    // the matcher counted graphemes (their first characters, in `buf`): each one's character place
    let mut map = Vec::with_capacity(buf.len()); let mut k = 0;
    for (ci, c) in hay.chars().enumerate() { if k < buf.len() && c == buf[k] { map.push(ci as u32); k += 1; } }
    idx.into_iter().filter_map(|g| map.get(g as usize).copied()).collect()
}

/// The best `n` of a list: (score, a shorter key first on equal scores).
struct Top<T> { n: usize, heap: BinaryHeap<std::cmp::Reverse<(i64, std::cmp::Reverse<usize>, u64, T)>>, seq: u64 }
impl<T: Ord> Top<T> {
    fn new(n: usize) -> Self { Top { n, heap: BinaryHeap::new(), seq: 0 } }
    fn push(&mut self, score: i64, len: usize, t: T) {
        if self.n == 0 { return }
        self.seq += 1;
        let item = std::cmp::Reverse((score, std::cmp::Reverse(len), u64::MAX - self.seq, t));
        if self.heap.len() < self.n { self.heap.push(item); } else if self.heap.peek().is_some_and(|w| item < *w) { self.heap.pop(); self.heap.push(item); }
    }
    fn into_scored(self) -> Vec<(i64, usize, T)> { self.heap.into_iter().map(|r| { let (s, l, _, t) = r.0; (s, l.0, t) }).collect() }
    fn into_sorted(self) -> Vec<T> { let mut v: Vec<_> = self.heap.into_iter().map(|r| r.0).collect(); v.sort_by(|a, b| b.cmp(a)); v.into_iter().map(|x| x.3).collect() }
}

thread_local! {
    static PATHS: std::cell::RefCell<Matcher> = std::cell::RefCell::new(Matcher::new(Config::DEFAULT.match_paths()));
    static NAMES: std::cell::RefCell<Matcher> = std::cell::RefCell::new(Matcher::new(Config::DEFAULT));
}

/// Search Everywhere's answer for one query: the rows of the asked tab (paths relative to the project), and whether
/// the lists are still being read.
pub fn rank(root: &str, scope: Scope, ask: &Ask) -> Value {
    let ix = get(root, scope);
    rank_in(&ix, ask)
}
pub fn rank_in(ix: &Arc<Index>, ask: &Ask) -> Value {
    let (fq, line, col) = split_line(&ask.q);
    let tab = if ask.tab.is_empty() { "all" } else { ask.tab.as_str() };
    let want_syms = (tab == "all" && !fq.is_empty()) || tab == "classes" || tab == "symbols";
    if want_syms { ix.want_syms(); }
    let pat = Pattern::new(fq, CaseMatching::Smart, Normalization::Smart, AtomKind::Fuzzy);
    let last = pat.atoms.last();
    let qn: String = fq.split_whitespace().last().unwrap_or("").to_ascii_lowercase();
    let qn = if fq.split_whitespace().count() > 1 { String::new() } else { qn };
    let dir = ask.current.as_deref().map(|c| c.rsplit_once('/').map(|x| x.0).unwrap_or(""));
    let b = Boost { open: ask.open.iter().map(|s| s.as_str()).collect(), recent: ask.recent.iter().map(|s| s.as_str()).collect(), dir };
    let n = if ask.n == 0 { 50 } else { ask.n.min(500) };
    let (nf, nc, ns, nr) = match tab { "files" => (n, 0, 0, 0), "classes" => (0, n, 0, 0), "symbols" => (0, 0, n, 0), "recent" => (0, 0, 0, n), _ if fq.is_empty() => (0, 0, 0, 8), _ => (15, 8, 6, 0) };
    let mut buf = Vec::new();
    // recently opened files (the window's list): no index needed
    let recent: Vec<Value> = if nr > 0 { PATHS.with(|m| { let m = &mut *m.borrow_mut(); let mut top = Top::new(nr);
        for (i, r) in ask.recent.iter().enumerate() { if let Some(s) = file_score(m, &pat, last, &qn, r, &Boost { open: vec![], recent: vec![], dir: None }, &mut buf) { top.push(s * 4 - i as i64, 0, r.clone()); } }
        top.into_sorted().into_iter().map(|p| { let hl = hl_of(m, &pat, &p, &mut buf); json!({"path": p, "hl": hl}) }).collect() }) } else { vec![] };
    // (0.15.0) not read yet, or past the list's limit: read from the folder for this query (complete, nothing kept)
    let direct = nf > 0 && !ix.foreign && !fq.is_empty() && (!ix.ready() || ix.files_capped.load(Acquire)) && ix.error.lock().unwrap().is_none();
    let files: Vec<Value> = if direct { PATHS.with(|m| {
        let m = &mut *m.borrow_mut();
        walk_rank(ix, nf, m, &pat, last, &qn, &b, &mut buf).into_iter().map(|p| { let hl = hl_of(m, &pat, &p, &mut buf); json!({"path": &*p, "hl": hl}) }).collect() }) }
    else if nf > 0 && ix.ready() { PATHS.with(|m| {
        let m = &mut *m.borrow_mut(); let mut top: Top<Box<str>> = Top::new(nf);
        let f = ix.files.read().unwrap();
        if fq.is_empty() {
            // nothing typed: open and recent files first, then the list in order
            for r in ask.recent.iter().chain(ask.open.iter()) { if f.contains(r.as_str()) { if let Some(s) = file_score(m, &pat, None, "", r, &b, &mut buf) { top.push(s + 100_000, r.len(), r.as_str().into()); } } }
            for p in f.iter().take(nf * 2) { top.push(0, p.len(), p.clone()); }
        } else { for p in f.iter() { if let Some(s) = file_score(m, &pat, last, &qn, p, &b, &mut buf) { top.push(s, p.len(), p.clone()); } } }
        let mut seen = std::collections::HashSet::new();
        top.into_sorted().into_iter().filter(|p| seen.insert(p.clone())).map(|p| { let hl = hl_of(m, &pat, &p, &mut buf); json!({"path": &*p, "hl": hl}) }).collect() }) } else { vec![] };
    let st = ix.sym_state.load(Acquire);
    let (classes, syms): (Vec<Value>, Vec<Value>) = if (nc > 0 || ns > 0) && st == 2 && !pat.atoms.is_empty() {
        let s = ix.syms.read().unwrap();
        let all: Vec<(&Box<str>, &FileSyms)> = s.by_file.iter().collect();
        type Item<'a> = (&'a str, u32, u8, &'a str);
        type Scored<'a> = Vec<(i64, usize, Item<'a>)>;
        // one part per core for a big list (a few million symbols): each with its own matcher
        fn rank_part<'a>(part: &[(&'a Box<str>, &'a FileSyms)], m: &mut Matcher, pat: &Pattern, fq: &str, open: &[&str], nc: usize, ns: usize) -> (Scored<'a>, Scored<'a>) {
            let mut buf = Vec::new(); let mut tc: Top<Item<'a>> = Top::new(nc); let mut ts: Top<Item<'a>> = Top::new(ns);
            for (path, fs) in part { for sy in fs.list.iter() {
                let class = super::symscan::is_class(sy.kind);
                if (class && nc == 0) || (!class && ns == 0) { continue }
                let name = fs.name(sy);
                if let Some(sc) = sym_score(m, pat, fq, name, &mut buf) {
                    let p: &'a str = path;
                    let sc = sc + if open.contains(&p) { 100 } else { 0 };
                    let item = (name, sy.line, sy.kind, p);
                    if class { tc.push(sc, name.len(), item); } else { ts.push(sc, name.len(), item); }
                }
            } }
            (tc.into_scored(), ts.into_scored())
        }
        let threads = if s.count > 150_000 { std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).clamp(1, 8) } else { 1 };
        let parts: Vec<(Vec<(i64, usize, Item)>, Vec<(i64, usize, Item)>)> = if threads == 1 { NAMES.with(|m| vec![rank_part(&all, &mut m.borrow_mut(), &pat, fq, &b.open, nc, ns)]) } else {
            let chunk = all.len().div_ceil(threads).max(1);
            std::thread::scope(|sc| { let hs: Vec<_> = all.chunks(chunk).map(|part| { let (pat, open) = (&pat, &b.open); sc.spawn(move || rank_part(part, &mut Matcher::new(Config::DEFAULT), pat, fq, open, nc, ns)) }).collect(); hs.into_iter().filter_map(|h| h.join().ok()).collect() })
        };
        let mut tc: Top<Item> = Top::new(nc); let mut ts: Top<Item> = Top::new(ns);
        for (c, o) in parts { for (sc, l, it) in c { tc.push(sc, l, it); } for (sc, l, it) in o { ts.push(sc, l, it); } }
        NAMES.with(|m| { let m = &mut *m.borrow_mut(); let mut buf = Vec::new();
            let mut row = |(name, line, kind, path): Item| { let hl = hl_of(m, &pat, name, &mut buf); json!({"name": name, "kind": super::symscan::kind_name(kind), "path": path, "line": line, "hl": hl}) };
            (tc.into_sorted().into_iter().map(&mut row).collect(), ts.into_sorted().into_iter().map(&mut row).collect()) })
    } else { (vec![], vec![]) };
    let err = ix.error.lock().unwrap().clone();
    let state = if err.is_some() { "error" } else if ix.ready() { "ready" } else { "indexing" };
    let syms_state = match st { 2 => "ready", 1 => "indexing", _ => "none" };
    let sc = ix.syms.read().map(|s| (s.count, s.capped)).unwrap_or_default();
    json!({"state": state, "error": err, "syms_state": syms_state, "files": files, "classes": classes, "syms": syms, "recent": recent,
        "count": ix.file_count(), "capped": ix.files_capped.load(Acquire), "direct": direct, "syms_count": sc.0, "syms_capped": sc.1, "line": line, "col": col})
}

/// Every place `name` is defined in a project (its symbols, the same as Go to Symbol's, kept up to date by the watcher;
/// read first if no one asked for them yet): (path relative to the project, line, kind). Waits for the symbols: not
/// for the window's thread.
pub fn definitions(root: &str, name: &str, max: usize) -> Vec<(String, u32, &'static str)> {
    if name.is_empty() { return vec![] }
    let ix = get(root, Scope::of(false));
    ix.want_syms();
    let t0 = Instant::now();
    while ix.sym_state.load(Acquire) != 2 {
        if ix.gone.load(Acquire) || t0.elapsed() > Duration::from_secs(120) { return vec![] }
        std::thread::sleep(Duration::from_millis(15));
    }
    let s = ix.syms.read().unwrap();
    let mut out = vec![];
    'all: for (p, fs) in &s.by_file { for sy in fs.list.iter() { if fs.name(sy) == name { out.push((p.to_string(), sy.line, super::symscan::kind_name(sy.kind))); if out.len() >= max { break 'all } } } }
    out
}

/// (0.18.0) The project's files whose path ends with `end` (whole names: "src/a.rs" is not "xsrc/a.rs"), the shortest
/// first, at most `max` (relative to the project); none: the first folder whose path ends that way. Waits for the
/// list to be read: not for the window's thread.
pub fn ending(root: &str, end: &str, max: usize) -> (Vec<String>, Option<String>) {
    let ix = get(root, Scope::of(false));
    let t0 = Instant::now();
    while !ix.ready() {
        if ix.gone.load(Acquire) || ix.error.lock().unwrap().is_some() || t0.elapsed() > Duration::from_secs(60) { return (vec![], None) }
        std::thread::sleep(Duration::from_millis(5));
    }
    let (tail, mid) = (format!("/{end}"), format!("/{end}/"));
    let mut files: Vec<String> = vec![]; let mut dir: Option<String> = None;
    let mut see = |p: &str| {
        if p == end || p.ends_with(&tail) { files.push(p.to_string()); }
        else if dir.is_none() { if p.starts_with(&mid[1..]) { dir = Some(end.to_string()); } else if let Some(i) = p.find(&mid) { dir = Some(p[..i + tail.len()].to_string()); } }
    };
    if !ix.files_capped.load(Acquire) { for p in ix.files.read().unwrap().iter() { see(p); } }
    // past the list's limit, or not in a list no watcher keeps up to date: read from the folder (nothing kept)
    if ix.files_capped.load(Acquire) || (files.is_empty() && dir.is_none() && super::fswatch::watch_id(&ix.root).is_none()) {
        let mut see = |p: &str| if p == end || p.ends_with(&tail) { files.push(p.to_string()); };
        for w in walkers(std::path::Path::new(&ix.root), &ix.root, ix.scope, |_| true) { for e in w.build().flatten() { if e.file_type().is_some_and(|t| t.is_file()) && let Some(r) = e.path().to_str().and_then(|p| rel_of(&ix.root, p)) { see(r); } } }
    }
    files.sort_by(|a, b| a.len().cmp(&b.len()).then(a.cmp(b))); files.dedup(); files.truncate(max);
    (files, dir)
}

/// A short list (Find Action's actions) ranked the same way: the places of the best `n` (all, in order, for no query).
pub fn rank_names(q: &str, names: &[&str], n: usize) -> Vec<usize> {
    let q = q.trim();
    if q.is_empty() { return (0..names.len().min(n)).collect() }
    let pat = Pattern::new(q, CaseMatching::Smart, Normalization::Smart, AtomKind::Fuzzy);
    NAMES.with(|m| { let m = &mut *m.borrow_mut(); let mut buf = Vec::new(); let mut top = Top::new(n);
        for (i, name) in names.iter().enumerate() { if let Some(s) = sym_score(m, &pat, q, name, &mut buf) { top.push(s, name.len(), std::cmp::Reverse(i)); } }
        top.into_sorted().into_iter().map(|r| r.0).collect() })
}

// ------------------------------------------------------------------ a project on another machine
/// The lists of an older Tern on the other machine (it sends them whole; ranked here): (when read, the index).
static FOREIGN: Mutex<Option<HashMap<Key, (Instant, Arc<Index>)>>> = Mutex::new(None);

/// Search Everywhere's answer for a project here or on another machine (that machine ranks; an older Tern there
/// sends its whole lists once, ranked here). Waits: not for the window's thread.
pub fn rank_any(root: &str, scope: Scope, ask: &Ask) -> Result<Value, String> {
    if !super::remote::is_remote(root) { return Ok(rank(root, scope, ask)) }
    // (the scope for this Tern there; the old flag, closest to it, for an older one)
    let include = scope.old_flag();
    match super::remote::call(root, "find_rank", json!({"root": root, "include": include, "scope": scope, "ask": ask})) {
        Ok(v) => Ok(v),
        Err(e) if e.contains("does not know") => {
            let key = (root.to_string(), scope);
            let have = FOREIGN.lock().unwrap().as_ref().and_then(|m| m.get(&key)).filter(|(t, _)| t.elapsed() < Duration::from_secs(120)).map(|x| x.1.clone());
            let ix = match have { Some(ix) => ix, None => {
                let v = super::remote::call(root, "index", json!({"root": root, "include": include}))?;
                let host_root = super::remote::split(root).map(|x| x.1.to_string()).unwrap_or_default();
                let ix = Index::new(&host_root, scope, true);
                { let mut f = ix.files.write().unwrap(); for p in v["files"].as_array().into_iter().flatten().filter_map(|x| x.as_str()) { if let Some(r) = rel_of(&host_root, p) { f.insert(r.into()); } } }
                { let mut s = ix.syms.write().unwrap(); let mut by: BTreeMap<Box<str>, Vec<(String, u8, u32)>> = BTreeMap::new();
                    for x in v["syms"].as_array().into_iter().flatten() { let (Some(p), Some(n)) = (x["path"].as_str(), x["name"].as_str()) else { continue }; let Some(r) = rel_of(&host_root, p) else { continue };
                        by.entry(r.into()).or_default().push((n.to_string(), super::symscan::kind_of(x["kind"].as_str().unwrap_or("")), x["line"].as_u64().unwrap_or(1) as u32)); s.count += 1; }
                    s.by_file = by.into_iter().filter_map(|(k, v)| Some((k, FileSyms::of(v)?))).collect(); }
                ix.files_ready.store(true, Release); ix.sym_state.store(2, Release);
                FOREIGN.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, (Instant::now(), ix.clone())); sweeper();
                ix
            } };
            Ok(rank_in(&ix, ask))
        }
        Err(e) => Err(e),
    }
}

/// (0.9.1) The chat's @ list: the project's files ranked for what follows the @ (the top `ask.n`, each with where the
/// letters are), where the project is: here (in the background: not for the window's thread), or on the machine that
/// has it (only the top rows come to the device). An older Tern there: its whole file list, as before, once (kept two
/// minutes), ranked here.
pub fn mention_any(root: &str, scope: Scope, ask: &Ask) -> Result<Value, String> {
    let ask = Ask { tab: "files".into(), ..ask.clone() };
    if !super::remote::is_remote(root) { return Ok(rank(root, scope, &ask)) }
    match super::remote::call(root, "find_rank", json!({"root": root, "include": scope.old_flag(), "scope": scope, "ask": ask})) {
        Err(e) if e.contains("does not know") => {
            let key = (format!("@{root}"), scope);
            let have = FOREIGN.lock().unwrap().as_ref().and_then(|m| m.get(&key)).filter(|(t, _)| t.elapsed() < Duration::from_secs(120)).map(|x| x.1.clone());
            let ix = match have { Some(ix) => ix, None => {
                let ix = Index::new(root, scope, true);
                { let mut f = ix.files.write().unwrap(); for p in super::files::search_files(root, 200_000) { if let Some(r) = rel_of(root, &p) { f.insert(r.into()); } } }
                ix.files_ready.store(true, Release);
                FOREIGN.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, (Instant::now(), ix.clone())); sweeper();
                ix
            } };
            Ok(rank_in(&ix, &ask))
        }
        r => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tree(name: &str, files: &[(&str, &str)]) -> String {
        let d = std::env::temp_dir().join(format!("tern-findex-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for (p, t) in files { let f = d.join(p); std::fs::create_dir_all(f.parent().unwrap()).unwrap(); std::fs::write(f, t).unwrap(); }
        std::fs::canonicalize(&d).unwrap().to_string_lossy().to_string()
    }
    fn wait_ready(root: &str, sc: Scope) -> Arc<Index> { let ix = get(root, sc); for _ in 0..500 { if ix.ready() { break } std::thread::sleep(Duration::from_millis(10)); } ix }
    fn paths(v: &Value, k: &str) -> Vec<String> { v[k].as_array().unwrap().iter().map(|x| x["path"].as_str().unwrap().to_string()).collect() }
    fn ask(q: &str, tab: &str) -> Ask { Ask { q: q.into(), tab: tab.into(), n: 50, ..Default::default() } }

    /// (0.15.0) Lazy is for what is drawn, never for what is found: while the list is first read ("Indexing…") and for
    /// a project past the list's limit, a search reads the folder directly and still finds a file deep in folders no
    /// one opened; dependency folders stay out without Include libraries, by name, with no .gitignore at all.
    #[test]
    fn search_finds_files_while_the_list_is_read_and_past_its_limit() {
        let root = tree("direct", &[("a/b/c/d/deep_needle.rs", ""), ("src/main.rs", ""), (".venv/lib/needle_in_venv.py", ""), ("node_modules/x/needle.js", "")]);
        assert!(!std::path::Path::new(&root).join(".gitignore").exists());
        // not read yet: the answer says indexing and has the file
        let ix = Index::new(&root, Scope::default(), false);
        let v = rank_in(&ix, &ask("needle", "files"));
        assert_eq!(v["state"], "indexing");
        assert_eq!(paths(&v, "files"), vec!["a/b/c/d/deep_needle.rs".to_string()], "{v}");
        // past the limit (its list not kept whole): still complete
        let ix = Index::new(&root, Scope::default(), false);
        ix.files_ready.store(true, Release); ix.files_capped.store(true, Release);
        assert_eq!(paths(&rank_in(&ix, &ask("deep", "files")), "files"), vec!["a/b/c/d/deep_needle.rs".to_string()]);
        // with Include libraries, the dependency folders too
        let ix = Index::new(&root, Scope { libs: true, gitignore: false }, false);
        let mut got = paths(&rank_in(&ix, &ask("needle", "files")), "files"); got.sort();
        assert_eq!(got, vec!["a/b/c/d/deep_needle.rs", ".venv/lib/needle_in_venv.py", "node_modules/x/needle.js"].iter().map(|s| s.to_string()).collect::<Vec<_>>().into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// (0.15.0) What the file list costs: a path's bytes, its box and the tree's share, about 100 bytes a file for
    /// usual paths; at the limit it stays far under Tern's 200 MB.
    #[test]
    fn the_file_lists_entries_are_small_and_its_limits_keep_it_bounded() {
        assert_eq!(std::mem::size_of::<Box<str>>(), 16, "a path is a pointer and a length, no capacity");
        let n = 20_000;
        let files: Vec<(String, String)> = (0..n).map(|i| (format!("src/module_{}/sub/file_{i}.rs", i / 100), String::new())).collect();
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let root = tree("size", &refs);
        let ix = wait_ready(&root, Scope::default());
        assert_eq!(ix.file_count(), n);
        let per = ix.mem_bytes() / n;
        assert!(per <= 110, "{per} bytes a file");
        // the limits: at most MAX_FILES files and MAX_NAME_BYTES of names; the worst case stays bounded
        assert!(MAX_FILES * (per + 16) <= 32 << 20, "{} MB at the limit", MAX_FILES * (per + 16) >> 20);
        assert!(MAX_NAME_BYTES <= 16 << 20);
        forget(&root);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Audit 2026-12 bugs 5 and 6: the obvious file ranked under unrelated ones (`input/state.rs`), and a query with a
    /// space or `:line` found nothing.
    #[test]
    fn the_obvious_file_comes_first_and_spaces_and_lines_work() {
        let root = tree("rank", &[("netlink-packet-route/src/tc/attribute.rs", ""), ("gpui-component/src/input/state.rs", ""), ("gpui-component/src/input/mod.rs", ""), ("instate/put/s.rs", ""),
            ("app/Http/Controllers/UserController.php", "<?php\nclass UserController {}\n"), ("app/Models/User.php", "<?php\nclass User {}\n"), ("tests/UserControllerTest.php", ""), ("vendor/x/User.php", "")]);
        let ix = wait_ready(&root, Scope::default());
        let v = rank_in(&ix, &ask("input/state.rs", "files"));
        assert_eq!(paths(&v, "files").first().map(String::as_str), Some("gpui-component/src/input/state.rs"), "{v}");
        let v = rank_in(&ix, &ask("user controller", "files"));
        assert!(paths(&v, "files").first().is_some_and(|p| p == "app/Http/Controllers/UserController.php"), "{v}");
        let v = rank_in(&ix, &ask("UserController.php:12", "files"));
        assert_eq!(paths(&v, "files").first().map(String::as_str), Some("app/Http/Controllers/UserController.php"), "{v}");
        assert_eq!((v["line"].as_u64(), v["col"].as_u64()), (Some(12), None));
        let v = rank_in(&ix, &ask("UserController.php:12:5", "files"));
        assert_eq!((v["line"].as_u64(), v["col"].as_u64()), (Some(12), Some(5)));
        // an exact file name first; the vendored copy below the project's own
        let v = rank_in(&ix, &ask("User.php", "files"));
        assert_eq!(paths(&v, "files").first().map(String::as_str), Some("app/Models/User.php"), "{v}");
        // the open tab and recent files are boosted
        let mut a = ask("user", "files"); a.open = vec!["tests/UserControllerTest.php".into()];
        assert_eq!(paths(&rank_in(&ix, &a), "files").first().map(String::as_str), Some("tests/UserControllerTest.php"));
        let _ = std::fs::remove_dir_all(&root); forget(&root);
    }

    /// Audit 2026-12 bugs 2 and 4: every opening walked and read the whole project again, and symbols stopped at
    /// 150,000. The list is kept (updated by the watcher) and the symbols come in the background.
    #[test]
    fn the_list_is_kept_and_follows_changes() {
        let root = tree("keep", &[("src/a.py", "class Alpha:\n    pass\n"), ("logo.png", "x"), (".gitignore", "ignored/\n"), ("ignored/x.py", "class Hidden: pass\n")]);
        let _ = std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status();
        crate::core::fswatch::watch(&root).unwrap();
        // (Settings' "Skip files listed in .gitignore": what .gitignore lists stays out, also of what changes later)
        let skip = Scope { libs: false, gitignore: true };
        let ix = wait_ready(&root, skip);
        assert!(ix.files.read().unwrap().contains("src/a.py") && !ix.files.read().unwrap().contains("ignored/x.py"));
        let again = get(&root, skip);
        assert!(Arc::ptr_eq(&ix, &again), "the same list answers the next time");
        // symbols: asked for, read in the background (the file rows answer meanwhile)
        let v = rank_in(&ix, &ask("Alpha", "classes"));
        assert!(v["syms_state"] != "none");
        let mut ok = false;
        for _ in 0..300 { let v = rank_in(&ix, &ask("Alpha", "classes")); if v["classes"].as_array().is_some_and(|a| !a.is_empty()) { ok = true; break } std::thread::sleep(Duration::from_millis(10)); }
        assert!(ok, "Alpha found");
        // a file made outside Tern is listed (and its symbols read); a removed one goes; an ignored one stays out
        std::thread::sleep(Duration::from_millis(300));
        std::fs::create_dir_all(format!("{root}/src/deep/er")).unwrap();
        std::fs::write(format!("{root}/src/deep/er/b.py"), "class Beta:\n    pass\n").unwrap();
        std::fs::write(format!("{root}/ignored/y.py"), "x").unwrap();
        std::fs::remove_file(format!("{root}/src/a.py")).unwrap();
        let mut seen = false;
        for _ in 0..300 { { let f = ix.files.read().unwrap(); if f.contains("src/deep/er/b.py") && !f.contains("src/a.py") { seen = true; break } } std::thread::sleep(Duration::from_millis(20)); }
        assert!(seen, "{:?}", ix.files.read().unwrap());
        assert!(!ix.files.read().unwrap().contains("ignored/y.py"), "an ignored file stays out");
        let mut beta = false;
        for _ in 0..100 { if rank_in(&ix, &ask("Beta", "classes"))["classes"].as_array().is_some_and(|a| !a.is_empty()) { beta = true; break } std::thread::sleep(Duration::from_millis(20)); }
        assert!(beta && rank_in(&ix, &ask("Alpha", "classes"))["classes"].as_array().unwrap().is_empty(), "symbols follow");
        // a folder removed: its files go
        std::fs::remove_dir_all(format!("{root}/src/deep")).unwrap();
        let mut gone = false;
        for _ in 0..300 { if !ix.files.read().unwrap().iter().any(|f| f.starts_with("src/deep")) { gone = true; break } std::thread::sleep(Duration::from_millis(20)); }
        assert!(gone);
        crate::core::fswatch::unwatch(&root);
        forget(&root);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Review 0.8.2 #1: the ranking cut names as bytes (`&name[..query.len()]`): a file or symbol whose name starts with
    /// a letter of more than one byte (`ü.txt`, `گزارش.md`, `ÜberController`; the matcher finds `u` in `Ü`) crashed it,
    /// and with it the app (Search Everywhere, Go to File, Find Action).
    #[test]
    fn names_with_accents_and_other_scripts_never_crash_the_ranking() {
        let root = tree("utf8", &[("ü.txt", ""), ("گزارش.md", ""), ("app/ÜberController.php", "<?php\nclass ÜberController {}\n"), ("docs/İndex.md", ""), ("plain.txt", "")]);
        let ix = wait_ready(&root, Scope::default());
        for q in ["u", "ü", "Ü", "über", "uber", "گز", "گزارش.md", "i", "index", "İndex.md", "docs/index.md", "s/İndex.md", "ber", "ü.txt:3"] {
            let _ = rank_in(&ix, &ask(q, "files"));
            let _ = rank_in(&ix, &ask(q, "all"));
        }
        assert_eq!(paths(&rank_in(&ix, &ask("ü.txt", "files")), "files").first().map(String::as_str), Some("ü.txt"));
        assert_eq!(paths(&rank_in(&ix, &ask("گزارش", "files")), "files").first().map(String::as_str), Some("گزارش.md"));
        assert_eq!(paths(&rank_in(&ix, &ask("docs/İndex.md", "files")), "files").first().map(String::as_str), Some("docs/İndex.md"));
        let mut found = false;
        for _ in 0..300 { let v = rank_in(&ix, &ask("uber", "classes")); if v["classes"].as_array().is_some_and(|a| !a.is_empty()) { found = true; break } std::thread::sleep(Duration::from_millis(10)); }
        assert!(found, "ÜberController found by `uber`");
        // Find Action's list is ranked on the window's thread
        assert!(!rank_names("u", &["Über alles", "Undo", "گزارش"], 5).is_empty());
        let _ = rank_names("گ", &["Über alles", "گزارش"], 5);
        assert!(starts_ci("Über", "über") && !starts_ci("ü", "u") && eq_ci("ÜBER", "über"));
        assert_eq!(suffix_ci("a/İndex.md", "index.md"), None, "İ is not plain i");
        assert_eq!(suffix_ci("docs/Ünder.md", "ünder.md"), Some(5));
        let _ = std::fs::remove_dir_all(&root); forget(&root);
    }

    /// Review 0.8.2 #8: the symbols' thread waited for the file list for ever when the project was forgotten while the
    /// list was being read (it never became ready), keeping the whole index alive.
    #[test]
    fn a_forgotten_list_ends_the_thread_waiting_for_it() {
        let ix = Index::new("/tern-no-such-project", Scope::default(), false);
        ix.want_syms();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(Arc::strong_count(&ix), 2, "the symbols' thread waits for the file list");
        ix.end();
        for _ in 0..200 { if Arc::strong_count(&ix) == 1 { break } std::thread::sleep(Duration::from_millis(10)); }
        assert_eq!(Arc::strong_count(&ix), 1, "the thread ended");
    }

    #[test]
    fn the_line_part_of_a_query() {
        assert_eq!(split_line("a.rs:12"), ("a.rs", Some(12), None));
        assert_eq!(split_line("src/a.rs:12:7"), ("src/a.rs", Some(12), Some(7)));
        assert_eq!(split_line("a.rs"), ("a.rs", None, None));
        assert_eq!(split_line(":12"), (":12", None, None));
        assert_eq!(split_line("std::fmt"), ("std::fmt", None, None));
    }

    /// (0.9.1 review) With gitignored files searched by default, logs and Laravel's storage came along: `*.log`,
    /// storage/logs, storage/app, storage/framework, bootstrap/cache and the public/storage link are never listed.
    #[test]
    fn logs_and_laravel_storage_are_never_listed() {
        let root = tree("never", &[(".gitignore", "*.log\n/storage/*.key\n/public/storage\n"), ("artisan", ""), ("app/User.php", ""), ("laravel.log", ""), ("storage/logs/laravel-2026.log", ""), ("storage/logs/old.txt", ""),
            ("storage/app/public/avatar.png", ""), ("storage/app/private/export.csv", ""), ("storage/framework/cache/data/x", ""), ("bootstrap/cache/packages.php", ""), ("sub/storage/logs/x.txt", ""), ("storage/README.md", "")]);
        std::fs::create_dir_all(format!("{root}/public")).unwrap(); std::os::unix::fs::symlink(format!("{root}/storage/app/public"), format!("{root}/public/storage")).unwrap();
        let ix = wait_ready(&root, Scope::default());
        let def: Vec<String> = ix.files.read().unwrap().iter().map(|x| x.to_string()).collect();
        assert!(def.contains(&"app/User.php".to_string()) && def.contains(&"storage/README.md".to_string()), "{def:?}");
        for f in &def { assert!(!f.ends_with(".log") && !f.starts_with("storage/logs") && !f.starts_with("storage/app") && !f.starts_with("storage/framework") && !f.starts_with("bootstrap/cache") && !f.starts_with("public/storage") && !f.starts_with("sub/storage/logs"), "{f} listed: {def:?}"); }
        // a change the watcher reports there is not listed either
        let sc = Scope::default();
        for p in ["laravel.log", "storage/logs/x.txt", "storage/app/public/a.png", "public/storage", "public/storage/a.png", "a/b/c.log"] { assert!(sc.skips_path(p), "{p}"); }
        for p in ["app/User.php", "storage/README.md", "public/index.php", "logs/app.txt"] { assert!(!sc.skips_path(p), "{p}"); }
        let _ = std::fs::remove_dir_all(&root); forget(&root);
    }

    /// (0.9.1, the owner's rule) Files .gitignore lists are found by default (component packages installed into the
    /// project); build and cache folders never; dependency folders of every language only with Include libraries
    /// (also when .gitignore lists them); Settings' "Skip files listed in .gitignore" hides the ignored ones.
    #[test]
    fn gitignored_files_are_found_and_libraries_only_when_asked() {
        let root = tree("scope", &[(".gitignore", "components/\nnode_modules/\nvendor/\n*.log\nbuild/\n"), ("src/app.ts", ""), ("components/ui/Button.tsx", ""), ("debug.log", ""),
            ("node_modules/left-pad/index.js", ""), ("vendor/laravel/framework/Str.php", ""), (".venv/lib/site.py", ""), ("ios/Pods/AFNetworking/AF.m", ""),
            ("build/out.js", ""), ("dist/x.js", ""), ("target/debug/x", ""), ("storage/framework/views/v.php", ""), ("bootstrap/cache/c.php", ""), ("bootstrap/app.php", ""), (".git/HEAD", ""), ("pkg/__pycache__/m.pyc", "")]);
        let _ = std::process::Command::new("git").args(["init", "-q"]).current_dir(&root).status();
        let list = |sc: Scope| { let ix = wait_ready(&root, sc); let v: Vec<String> = ix.files.read().unwrap().iter().map(|x| x.to_string()).collect(); v };
        let def = list(Scope::default());
        for f in ["src/app.ts", "components/ui/Button.tsx", "bootstrap/app.php", ".gitignore"] { assert!(def.contains(&f.to_string()), "{f} found by default: {def:?}"); }
        for f in ["debug.log", "node_modules/left-pad/index.js", "vendor/laravel/framework/Str.php", ".venv/lib/site.py", "ios/Pods/AFNetworking/AF.m", "build/out.js", "dist/x.js", "target/debug/x", "storage/framework/views/v.php", "bootstrap/cache/c.php", ".git/HEAD", "pkg/__pycache__/m.pyc"] {
            assert!(!def.contains(&f.to_string()), "{f} left out by default"); }
        let libs = list(Scope { libs: true, gitignore: false });
        for f in ["node_modules/left-pad/index.js", "vendor/laravel/framework/Str.php", ".venv/lib/site.py", "ios/Pods/AFNetworking/AF.m", "components/ui/Button.tsx"] { assert!(libs.contains(&f.to_string()), "{f} with Include libraries"); }
        assert!(!libs.iter().any(|f| f.starts_with("build/") || f.starts_with("dist/") || f.starts_with(".git/")), "never: {libs:?}");
        // Skip files listed in .gitignore: those stay out; with Include libraries the libraries come all the same
        let skip = list(Scope { libs: false, gitignore: true });
        assert!(skip.contains(&"src/app.ts".to_string()) && !skip.contains(&"components/ui/Button.tsx".to_string()) && !skip.contains(&"debug.log".to_string()), "{skip:?}");
        let skip_libs = list(Scope { libs: true, gitignore: true });
        assert!(skip_libs.contains(&"node_modules/left-pad/index.js".to_string()) && skip_libs.contains(&"vendor/laravel/framework/Str.php".to_string()) && !skip_libs.contains(&"components/ui/Button.tsx".to_string()) && !skip_libs.contains(&"build/out.js".to_string()), "{skip_libs:?}");
        // the old flag of an older Tern, both ways
        assert_eq!(Scope::of_old(true), Scope { libs: true, gitignore: false });
        assert_eq!(Scope::of_old(false), Scope { libs: false, gitignore: true }, "an older device's \"off\" keeps its meaning: .gitignore respected");
        assert_eq!(Scope::from_args(&json!({"include": false})), Scope { libs: false, gitignore: true });
        assert!(Scope::default().old_flag() && !Scope { libs: false, gitignore: true }.old_flag());
        assert_eq!(Scope::from_args(&json!({"include": true})), Scope { libs: true, gitignore: false });
        assert_eq!(Scope::from_args(&json!({"include": true, "scope": {"libs": false, "gitignore": true}})), Scope { libs: false, gitignore: true });
        // Go to File finds the gitignored component
        let v = rank_in(&wait_ready(&root, Scope::default()), &ask("Button", "files"));
        assert_eq!(paths(&v, "files").first().map(String::as_str), Some("components/ui/Button.tsx"), "{v}");
        for sc in [Scope::default(), Scope { libs: true, gitignore: false }, Scope { libs: false, gitignore: true }, Scope { libs: true, gitignore: true }] { let _ = get(&root, sc); }
        forget(&root);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// (0.9.1) Go to File and Search Everywhere show the typed letters bold: the destination sends their places with the
    /// top rows (characters, also in names with accents), and the chat's @ list is ranked the same way.
    #[test]
    fn the_rows_say_where_the_letters_matched() {
        let root = tree("hl", &[("app/Http/Controllers/UserController.php", "<?php\nclass UserController {}\n"), ("docs/über.md", ""), ("a/e\u{301}clair.txt", "")]);
        let ix = wait_ready(&root, Scope::default());
        let v = rank_in(&ix, &ask("usercon", "files"));
        let row = &v["files"][0];
        assert_eq!(row["path"], "app/Http/Controllers/UserController.php");
        let hl: Vec<u32> = serde_json::from_value(row["hl"].clone()).unwrap();
        let p: Vec<char> = "app/Http/Controllers/UserController.php".chars().collect();
        assert_eq!(hl.iter().map(|i| p[*i as usize]).collect::<String>().to_lowercase(), "usercon", "{hl:?}");
        assert!(hl.windows(2).all(|w| w[0] < w[1]));
        let v = rank_in(&ix, &ask("über", "files"));
        let hl: Vec<u32> = serde_json::from_value(v["files"][0]["hl"].clone()).unwrap();
        assert_eq!(hl, vec![5, 6, 7, 8], "characters, not bytes: {v}");
        let v = rank_in(&ix, &ask("clair", "files"));
        let hl: Vec<u32> = serde_json::from_value(v["files"][0]["hl"].clone()).unwrap();
        assert!(hl.iter().all(|i| (*i as usize) < "a/e\u{301}clair.txt".chars().count()), "{hl:?}");
        // symbols too; nothing typed: none
        let mut c = json!(null);
        for _ in 0..300 { c = rank_in(&ix, &ask("UsCo", "classes")); if c["classes"].as_array().is_some_and(|a| !a.is_empty()) { break } std::thread::sleep(Duration::from_millis(10)); }
        assert_eq!(c["classes"][0]["hl"], json!([0, 1, 4, 5]), "{c}");
        assert_eq!(rank_in(&ix, &ask("", "files"))["files"][0]["hl"], json!([]));
        // the chat's @ list: the top rows only, ranked here for a project here
        let m = mention_any(&root, Scope::default(), &Ask { q: "usrctrl".into(), n: 50, ..Default::default() }).unwrap();
        assert_eq!(m["files"][0]["path"], "app/Http/Controllers/UserController.php", "{m}");
        let _ = std::fs::remove_dir_all(&root); forget(&root);
    }
}
