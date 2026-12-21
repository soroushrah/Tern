//! (0.15.0) What a window says about its projects' folders (each one's network, its Claude account), for the code that
//! starts something in a folder and has no window to ask: Claude, terminals, debuggers, web pages, automations.
//!
//! Each window is one teller (`Teller`, kept by the Workspace; This Mac's engine is teller `ENGINE`) and says only its
//! own part: a window that opens or changes its choices never wipes what another one said. Tests run many windows in
//! one process at once (`cargo test`); with one list for the whole process, each window's start wiped the others'
//! choices (0.14.x: two network tests failed under load unless each ran in a process of its own).
//!
//! A folder belongs to the project whose root holds it (the longest such root), or, for a worktree session's folder
//! (in ~/.tern/worktrees), to its project. A root told by two tellers: the one told last.
use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

/// This Mac's engine (automations with the window closed): it reads every window's saved choices as one teller.
pub const ENGINE: u64 = 0;
static NEXT: AtomicU64 = AtomicU64::new(1);
static SEQ: AtomicU64 = AtomicU64::new(1);

/// A window's part of every list it tells (`core::accounts::sync_from`): its own id, made once; when it goes (the window
/// closes, a test ends) its part goes with it.
#[derive(Debug)]
pub struct Teller(u64);
impl Default for Teller { fn default() -> Self { Teller(NEXT.fetch_add(1, Ordering::Relaxed)) } }
impl Teller { pub fn id(&self) -> u64 { self.0 } }
impl Drop for Teller { fn drop(&mut self) { crate::core::accounts::forget(self.0) } }

/// One teller's part: when it was told (later wins a tie), root → value.
struct Part<V> { who: u64, seq: u64, roots: HashMap<String, V> }

/// Values by folder, told per teller.
pub struct Told<V> { parts: Mutex<Vec<Part<V>>> }
impl<V: Clone> Told<V> {
    pub const fn new() -> Self { Told { parts: Mutex::new(Vec::new()) } }
    /// What `who` says now (all of it: replaces what it said before). Returns what it said before.
    pub fn set(&self, who: u64, v: impl IntoIterator<Item = (String, V)>) -> HashMap<String, V> {
        let roots: HashMap<String, V> = v.into_iter().map(|(r, x)| (r.trim_end_matches('/').to_string(), x)).collect();
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let mut g = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        let old = g.iter().position(|p| p.who == who).map(|i| g.remove(i).roots).unwrap_or_default();
        g.push(Part { who, seq, roots });
        old
    }
    /// Nobody told anything yet.
    pub fn is_empty(&self) -> bool { self.parts.lock().unwrap_or_else(|e| e.into_inner()).is_empty() }
    /// `who` says nothing any more.
    pub fn forget(&self, who: u64) { self.parts.lock().unwrap_or_else(|e| e.into_inner()).retain(|p| p.who != who); }
    /// The project root holding `dir` and its value (the longest root; a worktree session's folder: its project's).
    pub fn find(&self, dir: &str) -> Option<(String, V)> {
        self.find_in(dir).or_else(|| crate::core::remote::wt::main_root(dir).and_then(|r| self.find_in(&r)))
    }
    fn find_in(&self, dir: &str) -> Option<(String, V)> {
        let d = dir.trim_end_matches('/');
        let g = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().flat_map(|p| p.roots.iter().map(move |(r, v)| (r, v, p.seq)))
            .filter(|(r, _, _)| d == r.as_str() || d.starts_with(&format!("{r}/")))
            .max_by_key(|(r, _, seq)| (r.len(), *seq))
            .map(|(r, v, _)| (r.clone(), v.clone()))
    }
    /// The value of exactly `key` (the one told last).
    pub fn get(&self, key: &str) -> Option<V> {
        let g = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        g.iter().filter_map(|p| p.roots.get(key).map(|v| (v, p.seq))).max_by_key(|x| x.1).map(|x| x.0.clone())
    }
    /// Every root told and its value (a root told by two: the one told last).
    pub fn all(&self) -> HashMap<String, V> {
        let g = self.parts.lock().unwrap_or_else(|e| e.into_inner());
        let mut by_seq: Vec<&Part<V>> = g.iter().collect(); by_seq.sort_by_key(|p| p.seq);
        by_seq.into_iter().flat_map(|p| p.roots.iter().map(|(r, v)| (r.clone(), v.clone()))).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// (0.15.0) Each window says only its own part: one window opening (or changing its choices) never wipes another's;
    /// a folder is in the longest root that holds it; a root two windows told is the last one's; a window gone takes
    /// its part with it.
    #[test]
    fn each_window_tells_only_its_own_part() {
        static T: Told<&'static str> = Told::new();
        let (a, b) = (Teller::default(), Teller::default());
        T.set(a.id(), [("/t/a/".to_string(), "A"), ("/t/shared".to_string(), "A")]);
        T.set(b.id(), [("/t/b".to_string(), "B"), ("/t/a/inner".to_string(), "B")]);
        assert_eq!(T.find("/t/a/src").map(|x| x.1), Some("A"), "window b's start kept window a's folder");
        assert_eq!(T.find("/t/a/inner/x").map(|x| x.1), Some("B"), "the longest root");
        assert_eq!(T.find("/t/ab"), None, "a longer name is not inside");
        T.set(b.id(), [("/t/b".to_string(), "B"), ("/t/shared".to_string(), "B")]);
        assert_eq!(T.find("/t/shared").map(|x| x.1), Some("B"), "told by two: the last");
        assert_eq!(T.get("/t/shared"), Some("B"));
        assert_eq!(T.find("/t/a/inner/x").map(|x| x.1), Some("A"), "b's new word replaced all of its old one");
        T.set(a.id(), [("/t/a".to_string(), "A2"), ("/t/shared".to_string(), "A2")]);
        assert_eq!(T.all().get("/t/shared"), Some(&"A2"));
        T.forget(a.id());
        assert_eq!(T.find("/t/a"), None); assert_eq!(T.find("/t/shared").map(|x| x.1), Some("B"), "a gone: b's word stays");
        T.forget(b.id());
    }
}
