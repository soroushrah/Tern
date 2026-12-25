//! Files changed outside Tern (Finder, a terminal, git, Claude's shell commands, the other Mac): one macOS file watcher
//! (FSEvents) per project folder. Changes are kept with a number; a reader asks for those after the number it last saw,
//! so the tree reloads only the folders it shows, in one batch, and a storm (git checkout, npm install) is one reload.
//! The same watcher serves a project worked on from another Mac (its Tern asks with `changes`).
use notify::{RecursiveMode, Watcher};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

/// The most changes kept per folder; past that, a reader reloads everything it shows.
const KEEP: usize = 4000;

/// `guest`: not this Mac's window's (a language server, another machine's Tern); `holds`: the readers holding it (a
/// language server's, see `hold`); `polled`: when another machine's Tern last asked (its file tree, Search Everywhere).
struct Entry { _w: notify::RecommendedWatcher, id: u64, guest: bool, holds: usize, polled: Option<std::time::Instant>, real: String, seq: u64, paths: VecDeque<(u64, String)>, git: u64, lost: u64, woken: bool, used: std::time::Instant }
/// Another machine's Tern that asked this long ago no longer counts as using a watcher.
const POLL_IDLE: std::time::Duration = std::time::Duration::from_secs(300);
static HUB: Mutex<Option<HashMap<String, Entry>>> = Mutex::new(None);
/// Called (on the watcher's thread) when a folder has new changes no reader has seen: the app wakes once per batch.
static WAKE: Mutex<Option<Box<dyn Fn(&str) + Send>>> = Mutex::new(None);

pub fn on_wake(f: impl Fn(&str) + Send + 'static) { *WAKE.lock().unwrap() = Some(Box::new(f)); }

/// What changed since `after`.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Changes { pub seq: u64, pub paths: Vec<String>, pub git: bool, pub all: bool }

/// How a changed path counts: inside .git only what moves git's status (index, HEAD, branches); else the path.
fn classify(root: &str, p: &str) -> Option<bool> {
    let rel = p.strip_prefix(root)?.trim_start_matches('/');
    if rel == ".git" || rel.starts_with(".git/") {
        let r = rel.trim_start_matches(".git").trim_start_matches('/');
        return if r == "index" || r == "HEAD" || r.starts_with("refs/") || r == "packed-refs" || r == "MERGE_HEAD" { Some(true) } else { None };
    }
    Some(false)
}

fn note(root: &str, paths: Vec<std::path::PathBuf>, rescan: bool) {
    let mut wake = false;
    // Search Everywhere's file list of this folder follows the same changes (core/findex.rs), after the lock is let go
    let mut listed: Vec<String> = vec![];
    {
        let mut g = HUB.lock().unwrap();
        let Some(e) = g.as_mut().and_then(|h| h.get_mut(root)) else { return };
        if rescan { e.seq += 1; e.lost = e.seq; }
        for p in paths {
            let mut p = p.to_string_lossy().to_string();
            // macOS reports the real path (/private/var… for /var…): back to the folder as Tern names it
            if e.real != root { if let Some(rest) = p.strip_prefix(&e.real) { p = format!("{root}{rest}"); } }
            match classify(root, &p) {
                Some(true) => { e.seq += 1; e.git = e.seq; }
                Some(false) => { e.seq += 1; let s = e.seq; listed.push(p.clone()); e.paths.push_back((s, p)); if e.paths.len() > KEEP { if let Some((s, _)) = e.paths.pop_front() { e.lost = e.lost.max(s); } } }
                None => {}
            }
        }
        if !e.woken && (e.git > 0 || !e.paths.is_empty() || e.lost > 0) { e.woken = true; wake = true; }
    }
    if !listed.is_empty() || rescan { super::findex::changed(root, &listed, rescan); }
    // (0.9.1) Local History keeps each changed file as it is now (in the background, here where the project is)
    if !rescan { super::localhistory::noticed(root, &listed); }
    if wake { if let Some(f) = WAKE.lock().unwrap().as_ref() { f(root); } }
}

/// Watch a project folder (again: nothing new). A folder that does not exist is refused.
pub fn watch(root: &str) -> Result<(), String> { watch_ex(root, false) }
/// For another Mac's Tern: dropped when it stops asking (unless this Mac's own window shows the folder too, or a
/// language server holds it).
pub fn watch_guest(root: &str) -> Result<(), String> {
    watch_ex(root, true)?;
    if let Some(e) = HUB.lock().unwrap().as_mut().and_then(|h| h.get_mut(root.trim_end_matches('/'))) { e.polled = Some(std::time::Instant::now()); }
    Ok(())
}
/// A reader's hold on a folder's watcher (a language server's): the watcher stays while any hold, this Mac's window or
/// another machine's Tern uses it; letting go of the last hold stops a watcher no one else uses. One reader's end never
/// takes away another's watcher.
pub struct Hold { root: String, id: Mutex<Option<u64>> }
pub fn hold(root: &str) -> Result<Hold, String> { let h = Hold { root: root.trim_end_matches('/').to_string(), id: Mutex::new(None) }; h.renew()?; Ok(h) }
impl Hold {
    /// Still watched (started again if it was stopped meanwhile). True: a new watcher since the last look (changes
    /// may have been missed in between).
    pub fn renew(&self) -> Result<bool, String> {
        let mut mine = self.id.lock().unwrap();
        if mine.is_some() && watch_id(&self.root) == *mine { return Ok(false) }
        watch_ex(&self.root, true)?;
        let mut g = HUB.lock().unwrap();
        let Some(e) = g.as_mut().and_then(|h| h.get_mut(&self.root)) else { return Err(format!("{} is not watched", self.root)) };
        let was = mine.replace(e.id);
        e.holds += 1;
        Ok(was.is_some())
    }
}
impl Drop for Hold {
    fn drop(&mut self) {
        let Some(id) = *self.id.lock().unwrap() else { return };
        let gone = { let mut g = HUB.lock().unwrap(); match g.as_mut() {
            Some(h) => match h.get_mut(&self.root) {
                Some(e) if e.id == id => { e.holds = e.holds.saturating_sub(1); if e.holds == 0 && e.guest && e.polled.is_none_or(|t| t.elapsed() >= POLL_IDLE) { h.remove(&self.root).into_iter().collect() } else { vec![] } }
                _ => vec![],
            },
            None => vec![] } };
        release(gone);
    }
}
fn watch_ex(root: &str, guest: bool) -> Result<(), String> {
    let root = root.trim_end_matches('/').to_string();
    {
        let mut g = HUB.lock().unwrap();
        if let Some(e) = g.get_or_insert_with(HashMap::new).get_mut(&root) { e.used = std::time::Instant::now(); if !guest { e.guest = false; } return Ok(()) }
    }
    if !std::path::Path::new(&root).is_dir() { return Err(format!("{root} is not a folder")) }
    let r2 = root.clone();
    let mut w = notify::recommended_watcher(move |ev: notify::Result<notify::Event>| match ev {
        Ok(ev) => { let rescan = ev.need_rescan(); if !matches!(ev.kind, notify::EventKind::Access(_)) || rescan { note(&r2, ev.paths, rescan); } }
        Err(_) => note(&r2, vec![], true),
    }).map_err(|e| e.to_string())?;
    w.watch(std::path::Path::new(&root), RecursiveMode::Recursive).map_err(|e| e.to_string())?;
    let mut g = HUB.lock().unwrap();
    static IDS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let id = IDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // (a watcher started meanwhile by another reader is kept: this one goes)
    let h = g.get_or_insert_with(HashMap::new);
    if let Some(e) = h.get_mut(&root) { if !guest { e.guest = false; } drop(g); release_watcher(w); return Ok(()) }
    h.insert(root.clone(), Entry { _w: w, id, guest, holds: 0, polled: None, real: std::fs::canonicalize(&root).map(|p| p.to_string_lossy().to_string()).unwrap_or(root.clone()), seq: 0, paths: VecDeque::new(), git: 0, lost: 0, woken: false, used: std::time::Instant::now() });
    Ok(())
}

/// This Mac's window no longer shows it (a guest still asking starts its own watcher again: it reads everything once;
/// a language server's hold keeps it).
pub fn unwatch(root: &str) {
    let root = root.trim_end_matches('/');
    let gone = { let mut g = HUB.lock().unwrap(); match g.as_mut() {
        Some(h) if h.get(root).is_some_and(|e| e.holds > 0) => { if let Some(e) = h.get_mut(root) { e.guest = true; } vec![] }
        Some(h) => h.remove(root).into_iter().collect::<Vec<_>>(),
        None => vec![] } };
    release(gone);
}
/// Watchers are stopped with no lock held, on a thread of their own: stopping one waits for its thread, which may be
/// waiting for the lock to note a change (the window froze when a project was left while files changed).
fn release(gone: Vec<Entry>) { if !gone.is_empty() { std::thread::spawn(move || drop(gone)); } }
fn release_watcher(w: notify::RecommendedWatcher) { std::thread::spawn(move || drop(w)); }
/// Which watcher watches a folder now (a new number each time one starts: changes may have been missed in between).
pub fn watch_id(root: &str) -> Option<u64> { HUB.lock().unwrap().as_ref().and_then(|h| h.get(root.trim_end_matches('/'))).map(|e| e.id) }
/// The watched folder that has this one in it (else the folder itself): a folder of a project needs no watcher of its own.
pub fn over(folder: &str) -> String { let f = folder.trim_end_matches('/'); HUB.lock().unwrap().as_ref().and_then(|h| h.keys().filter(|k| f == k.as_str() || f.starts_with(&format!("{k}/"))).min_by_key(|k| k.len()).cloned()).unwrap_or_else(|| f.to_string()) }
pub fn watching(root: &str) -> bool { HUB.lock().unwrap().as_ref().is_some_and(|h| h.contains_key(root.trim_end_matches('/'))) }

/// The changes after `after` (paths once each, in order); `all` when some were lost or the system asked for a rescan.
/// The folder's reader is woken again by the next change.
pub fn changes(root: &str, after: u64) -> Changes {
    let mut g = HUB.lock().unwrap();
    let Some(e) = g.as_mut().and_then(|h| h.get_mut(root.trim_end_matches('/'))) else { return Changes::default() };
    e.woken = false; e.used = std::time::Instant::now();
    let mut paths: Vec<String> = vec![];
    for (s, p) in &e.paths { if *s > after && !paths.contains(p) { paths.push(p.clone()); } }
    // what every reader has seen long ago is dropped (a reader asks at least every few seconds)
    // (a slower reader that had not seen one yet reads everything again: it is told `all`, never silently short)
    while e.paths.len() > KEEP / 2 && e.paths.front().is_some_and(|x| x.0 <= after) { if let Some((s, _)) = e.paths.pop_front() { e.lost = e.lost.max(s); } }
    Changes { seq: e.seq, paths, git: e.git > after, all: e.lost > after }
}

/// Watchers no one asked about for `idle` (a project closed, a guest gone).
pub fn drop_idle(idle: std::time::Duration) { drop_idle_where(idle, None) }
/// The same for one folder only (tests: another test's idle watcher is not this test's to stop).
#[cfg(test)]
pub fn drop_idle_in(root: &str, idle: std::time::Duration) { drop_idle_where(idle, Some(root)) }
fn drop_idle_where(idle: std::time::Duration, only: Option<&str>) {
    let gone = { let mut g = HUB.lock().unwrap(); match g.as_mut() {
        Some(h) => { let old: Vec<String> = h.iter().filter(|(k, e)| only.is_none_or(|r| r == k.as_str()) && e.guest && e.holds == 0 && e.used.elapsed() >= idle).map(|(k, _)| k.clone()).collect(); old.into_iter().filter_map(|k| h.remove(&k)).collect::<Vec<_>>() }
        None => vec![] } };
    release(gone);
}

/// The folders to reload for these changed paths: each one's folder, and the path itself (a folder made or removed).
pub fn dirs_of(paths: &[String]) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for p in paths { for d in [p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default(), p.clone()] { if !d.is_empty() && !out.contains(&d) { out.push(d); } } }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wait(root: &str, after: u64, f: impl Fn(&Changes) -> bool) -> Changes {
        for _ in 0..100 { let c = changes(root, after); if f(&c) { return c } std::thread::sleep(std::time::Duration::from_millis(50)); }
        changes(root, after)
    }
    #[test]
    fn sees_files_made_renamed_and_removed_outside_tern() {
        let dir = std::env::temp_dir().join(format!("tern-fsw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(dir.join("sub")).unwrap(); std::fs::create_dir_all(dir.join(".git/objects")).unwrap();
        // macOS gives /private/var for /var: watch the real path
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
        watch(&root).unwrap(); watch(&root).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        let s0 = changes(&root, 0).seq;
        std::fs::write(format!("{root}/sub/a.txt"), "x").unwrap();
        let c = wait(&root, s0, |c| c.paths.iter().any(|p| p.ends_with("/sub/a.txt")));
        assert!(c.paths.iter().any(|p| p.ends_with("/sub/a.txt")), "{c:?}");
        assert!(dirs_of(&c.paths).contains(&format!("{root}/sub")));
        // git's own objects are not changes; its index is (git status moves)
        std::fs::write(format!("{root}/.git/objects/zz"), "x").unwrap();
        std::fs::write(format!("{root}/.git/index"), "x").unwrap();
        let c2 = wait(&root, c.seq, |c| c.git);
        assert!(c2.git && !c2.paths.iter().any(|p| p.contains("/.git/")), "{c2:?}");
        std::fs::rename(format!("{root}/sub/a.txt"), format!("{root}/b.txt")).unwrap();
        let c3 = wait(&root, c2.seq, |c| c.paths.iter().any(|p| p.ends_with("/b.txt")));
        assert!(c3.paths.iter().any(|p| p.ends_with("/b.txt")) && c3.paths.iter().any(|p| p.ends_with("/sub/a.txt")), "{c3:?}");
        std::fs::remove_file(format!("{root}/b.txt")).unwrap();
        let c4 = wait(&root, c3.seq, |c| !c.paths.is_empty());
        assert!(c4.paths.iter().any(|p| p.ends_with("/b.txt")), "{c4:?}");
        unwatch(&root); assert!(!watching(&root));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod hold_tests {
    use super::*;
    /// Review 0.8.2 #4 / #9: a language server's end stopped the folder's watcher even when another language server, or
    /// the other machine's file tree, still used it (their changes stopped coming). A watcher stays while anyone uses it.
    #[test]
    fn a_watcher_stays_while_anyone_uses_it() {
        let dir = std::env::temp_dir().join(format!("tern-fsw-hold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
        // two language servers: the first one's end leaves the second its watcher
        let (a, b) = (hold(&root).unwrap(), hold(&root).unwrap());
        drop(a); assert!(watching(&root), "the other server still uses it");
        assert_eq!(b.renew(), Ok(false), "the same watcher");
        drop(b); assert!(!watching(&root), "no one uses it: stopped");
        // the other machine's file tree asks about it: a language server's end leaves it
        watch_guest(&root).unwrap();
        let c = hold(&root).unwrap(); drop(c);
        assert!(watching(&root), "the other machine's tree still uses it");
        drop_idle_in(&root, std::time::Duration::ZERO); assert!(!watching(&root), "idle and held by no one: stopped");
        // this Mac's window lets go while a language server holds it: kept until the server ends
        watch(&root).unwrap();
        let d = hold(&root).unwrap();
        unwatch(&root); assert!(watching(&root), "the language server still uses it");
        drop_idle_in(&root, std::time::Duration::ZERO); assert!(watching(&root), "held: never dropped as idle");
        drop(d); assert!(!watching(&root));
        // stopped meanwhile (by anyone): the next look starts it again and says it is new
        let e = hold(&root).unwrap();
        { let gone = HUB.lock().unwrap().as_mut().and_then(|h| h.remove(&root)); drop(gone); }
        assert_eq!(e.renew(), Ok(true), "a new watcher: changes may have been missed");
        assert!(watching(&root));
        drop(e); assert!(!watching(&root));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod host_tests {
    /// The other Mac's Tern asks what changed in a folder it shows: the first answer marks where to start, the next
    /// gives what was made, renamed or removed meanwhile (by anyone on this Mac).
    #[test]
    fn another_mac_is_told_what_changed() {
        let dir = std::env::temp_dir().join(format!("tern-fsw-host-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
        let ask = |after: u64| crate::core::remote::host::call("fs_changes", &serde_json::json!({"root": root, "after": after})).unwrap();
        let first = ask(0); let s0 = first["seq"].as_u64().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        std::fs::write(format!("{root}/made-there.txt"), "x").unwrap();
        let mut got = serde_json::Value::Null;
        for _ in 0..100 { got = ask(s0); if got["paths"].as_array().is_some_and(|a| a.iter().any(|p| p.as_str().is_some_and(|p| p.ends_with("/made-there.txt")))) { break } std::thread::sleep(std::time::Duration::from_millis(50)); }
        assert!(got["paths"].to_string().contains("made-there.txt"), "{got}");
        assert!(got["seq"].as_u64().unwrap() > s0);
        super::unwatch(&root);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

// ---------------------------------------------------------------------- recheck of 0.6.0 (plans/review-0.6.0-recheck.md)
#[cfg(test)]
mod recheck_tests {
    /// Recheck N0 (found when a full test run hung; in the app since 0.5.11): `unwatch` and `drop_idle` drop a watcher
    /// while they hold HUB. Dropping it waits for the watcher's own thread to end (notify: FsEventWatcher::stop joins
    /// it). When that thread is delivering a change at that moment, it is in `note`, waiting for HUB: each waits for
    /// the other, for ever. `unwatch` runs on the window's thread (switching or closing a project: ui/fswatch.rs:28),
    /// so Tern freezes for good; the chance is highest while files change in the project being left (Claude working,
    /// npm install, git checkout). On a Mac others work on, `drop_idle` does the same to the thread that serves them,
    /// and the window freezes at its next look at the changes.
    /// Fix: take the entries out of the map while holding HUB, and drop them after the lock is released (on a
    /// background thread, so the window never waits for a watcher to stop).
    /// Run alone (when it hangs, HUB stays locked for the rest of the test program):
    /// cargo test a_watcher_is_dropped_without_waiting -- --ignored
    #[test]
    fn a_watcher_is_dropped_without_waiting_for_its_own_thread() {
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
        use std::sync::Arc;
        let dir = std::env::temp_dir().join(format!("tern-recheck-fswatch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string();
        // files change in the folder all the time (Claude working there)
        let stop = Arc::new(AtomicBool::new(false));
        let (s2, r2) = (stop.clone(), root.clone());
        let writer = std::thread::spawn(move || { let mut i = 0u64; while !s2.load(Ordering::Relaxed) { let _ = std::fs::write(format!("{r2}/f{}.txt", i % 50), i.to_string()); i += 1; if i % 20 == 0 { std::thread::sleep(std::time::Duration::from_millis(1)); } } });
        // the user switches away from the project and back, again and again
        let rounds = Arc::new(AtomicUsize::new(0));
        let (tx, rx) = std::sync::mpsc::channel();
        let (n2, r3) = (rounds.clone(), root.clone());
        std::thread::spawn(move || { for _ in 0..400 { super::watch(&r3).unwrap(); std::thread::sleep(std::time::Duration::from_millis(15)); super::unwatch(&r3); n2.fetch_add(1, Ordering::Relaxed); } let _ = tx.send(()); });
        let done = rx.recv_timeout(std::time::Duration::from_secs(90)).is_ok();
        stop.store(true, Ordering::Relaxed); let _ = writer.join();
        if done { let _ = std::fs::remove_dir_all(&dir); }
        assert!(done, "switching away from a project froze at the {}th time: unwatch holds the watchers' lock and waits for a watcher thread that waits for that lock", rounds.load(Ordering::Relaxed) + 1);
    }
}
