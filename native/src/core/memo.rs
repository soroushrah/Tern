//! (0.11.3) The one way Tern keeps slow answers while it draws. Rule (CLAUDE.md): nothing slow runs while the window
//! draws (a frame is ~8 ms, many times a second): no Keychain, no program, no network, no reading or parsing files.
//! Such a value comes through a `Memo`: kept until its time runs out or, for a file, until the file changes (its
//! size and time of change, one cheap look per frame instead of a read and a parse), and forgotten at once where
//! Tern itself changes it.
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// `forgets` counts them: a value read while it was forgotten (a write going on meanwhile) is used once, never kept.
pub struct Memo<V: Clone> { m: Mutex<Option<HashMap<String, (V, Instant, String)>>>, forgets: std::sync::atomic::AtomicU64 }

impl<V: Clone> Memo<V> {
    pub const fn new() -> Self { Memo { m: Mutex::new(None), forgets: std::sync::atomic::AtomicU64::new(0) } }
    /// The kept value for `key` while younger than `ttl` and its `stamp` (see `stamp`) is the same; else `f()`, kept.
    pub fn get(&self, key: &str, ttl: Duration, stamp: &str, f: impl FnOnce() -> V) -> V {
        if let Some((v, at, s)) = self.m.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(key))
            && at.elapsed() < ttl && s == stamp { return v.clone() }
        let before = self.forgets.load(std::sync::atomic::Ordering::SeqCst);
        let v = f();
        if self.forgets.load(std::sync::atomic::Ordering::SeqCst) != before { return v }
        let mut g = self.m.lock().unwrap_or_else(|e| e.into_inner());
        let m = g.get_or_insert_with(Default::default);
        // a bound: keys that come and go (paths, ids) never pile up
        if m.len() > 512 { m.clear(); }
        m.insert(key.to_string(), (v.clone(), Instant::now(), stamp.to_string()));
        v
    }
    pub fn forget(&self, key: &str) { self.forgets.fetch_add(1, std::sync::atomic::Ordering::SeqCst); if let Some(m) = self.m.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { m.remove(key); } }
    pub fn clear(&self) { self.forgets.fetch_add(1, std::sync::atomic::Ordering::SeqCst); if let Some(m) = self.m.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { m.clear(); } }
}

impl<V: Clone> Default for Memo<V> { fn default() -> Self { Self::new() } }

/// What changes when any of these files or folders changes (size and time of change; "-" when missing).
pub fn stamp<P: AsRef<Path>>(paths: &[P]) -> String {
    let mut s = String::new();
    for p in paths {
        match std::fs::metadata(p.as_ref()) {
            Ok(m) => { let t = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_nanos()).unwrap_or(0); s.push_str(&format!("{}:{t};", m.len())); }
            Err(_) => s.push_str("-;"),
        }
    }
    s
}

/// For a value read from files: kept as long as the files stay the same (looked at again after `FILES_TTL` anyway).
pub const FILES_TTL: Duration = Duration::from_secs(60);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_kept_value_is_read_again_when_its_file_changes_or_it_is_forgotten() {
        let d = std::env::temp_dir().join(format!("tern-memo-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&d);
        let f = d.join("a.json");
        std::fs::write(&f, "1").unwrap();
        static M: Memo<String> = Memo::new();
        let read = || M.get("a", FILES_TTL, &stamp(&[&f]), || std::fs::read_to_string(&f).unwrap());
        assert_eq!(read(), "1");
        std::fs::write(&f, "22").unwrap();
        assert_eq!(read(), "22", "the file changed: read again");
        let n = std::sync::atomic::AtomicU32::new(0);
        for _ in 0..5 { M.get("b", Duration::from_secs(60), "", || { n.fetch_add(1, std::sync::atomic::Ordering::Relaxed); 1.to_string() }); }
        assert_eq!(n.load(std::sync::atomic::Ordering::Relaxed), 1, "kept between frames");
        M.forget("b");
        M.get("b", Duration::from_secs(60), "", || { n.fetch_add(1, std::sync::atomic::Ordering::Relaxed); 1.to_string() });
        assert_eq!(n.load(std::sync::atomic::Ordering::Relaxed), 2, "forgotten: read again");
        // a write going on while it is read (forgotten meanwhile): that read is used once, never kept
        static W: Memo<u32> = Memo::new();
        assert_eq!(W.get("k", Duration::from_secs(60), "", || { W.forget("k"); 1 }), 1);
        assert_eq!(W.get("k", Duration::from_secs(60), "", || 2), 2, "the old value was not kept");
        assert_eq!(stamp(&[d.join("missing")]), "-;");
        let _ = std::fs::remove_dir_all(&d);
    }
}
