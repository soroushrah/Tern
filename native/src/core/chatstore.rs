//! (0.18.1) How this window's state is written: only what changed.
//!
//! Before, one changed word in one conversation wrote the whole state again (every message of every session of every
//! project, 8 MB for a few weeks of work), each second Claude worked: 2 GB in four minutes. Now `state.json` has the
//! projects, settings and sessions without their messages, and is written only when it reads differently; the messages
//! are rows of a small SQLite database beside it (`state.chats.db`, as Zed and VS Code keep theirs), one row a message,
//! and a save writes the rows of the messages that changed (`core/msgs.rs`: the same pointer is the same message).
//!
//! Nothing is lost at a quit or a crash: each save is one transaction, written before the `state.json` that names its
//! sessions; the rows of a session that is gone go after it. An older Tern's state (messages inside `state.json`)
//! opens as it is and moves over at the first save; messages found in `state.json` always win (an older Tern wrote
//! them last). When the database cannot be used, the messages go back into `state.json`, as before.
use super::claude::Msg;
use super::msgs::Msgs;
use super::store::Saved;
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The last messages of each conversation kept (Claude Code's own transcript has them all).
pub const KEEP: usize = 200;

/// A message as it is kept: without what only this run needs (streaming, open cards) and with long outputs cut.
fn slim_msg(m: &Msg) -> Msg {
    match m {
        Msg::Tool(t) => { let mut t = t.clone(); t.input = None; t.t0 = None; t.open = false; t.result = t.result.map(|r| r.chars().take(1500).collect()); t.kids = t.kids.tail(30).iter().map(slim_msg).collect(); Msg::Tool(t) }
        Msg::User { text, .. } => Msg::User { text: text.clone(), images: vec![] },
        Msg::Text { text, .. } => Msg::Text { text: text.clone(), streaming: false, open: false },
        Msg::Thinking { text, ms, .. } => Msg::Thinking { text: text.chars().take(4000).collect(), streaming: false, open: false, ms: *ms, t0: None },
        x => x.clone(),
    }
}
/// The database of the state file `p`.
pub fn db_path(p: &Path) -> PathBuf { p.with_extension("chats.db") }
/// The database's files moved with the state file they belong to (a state that could not be read is kept aside).
pub fn move_aside(from: &Path, to: &Path) {
    let (a, b) = (db_path(from).into_os_string(), db_path(to).into_os_string());
    for end in ["", "-wal", "-shm"] { let (mut x, mut y) = (a.clone(), b.clone()); x.push(end); y.push(end); let _ = std::fs::rename(x, y); }
}

/// One conversation as the database has it: its messages, each under its key (keys go up by one; the first message of
/// the conversation in memory has key `base`), with the hash of what was written.
#[derive(Default)]
struct Kept { base: i64, rows: std::collections::VecDeque<(i64, Arc<Msg>, u64)> }

/// Writes one window's state. One at a time (the window keeps it behind a lock: the second's save and the one at quit).
pub struct Saver { path: PathBuf, db: Option<Connection>, kept: HashMap<String, Kept>, json: Option<u64>, #[cfg(test)] pub wrote: Wrote }
/// (tests) What the last save wrote.
#[cfg(test)] #[derive(Default, Debug, PartialEq, Clone, Copy)] pub struct Wrote { pub rows: usize, pub json: bool }

fn hash(t: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); h.finish() }
fn connect(p: &Path) -> rusqlite::Result<Connection> {
    let c = Connection::open(p)?;
    c.busy_timeout(std::time::Duration::from_secs(2))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-512; CREATE TABLE IF NOT EXISTS msgs(sid TEXT NOT NULL, i INTEGER NOT NULL, m TEXT NOT NULL, PRIMARY KEY(sid, i)) WITHOUT ROWID;")?;
    Ok(c)
}

impl Saver {
    /// The state `s` (just read from `path`) with its conversations, and the saver that goes on from there.
    pub fn open(path: &Path, s: &mut Saved) -> Saver {
        let f = db_path(path);
        if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
        // a database that cannot be read is kept aside, never written over (its conversations come back from Claude
        // Code's transcripts: `restore_from_transcripts`)
        let db = connect(&f).or_else(|_| { move_aside(path, &path.with_file_name(format!("state.unreadable-{}.json", super::claude::now_ms()))); connect(&f) }).ok();
        let mut me = Saver { path: path.to_path_buf(), db, kept: HashMap::new(), json: None, #[cfg(test)] wrote: Wrote::default() };
        let _ = me.read(s);
        me
    }
    fn read(&mut self, s: &mut Saved) -> rusqlite::Result<()> {
        let Some(db) = &self.db else { return Ok(()) };
        let mut q = db.prepare("SELECT i, m FROM msgs WHERE sid = ?1 ORDER BY i")?;
        for x in s.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()) {
            let mut k = Kept::default();
            let rows = q.query_map([&x.id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            for (i, t) in rows.flatten() { if let Ok(m) = serde_json::from_str::<Msg>(&t) { k.rows.push_back((i, Arc::new(m), hash(&t))); } }
            if k.rows.is_empty() { continue }
            k.base = k.rows[0].0;
            // (an older Tern wrote its messages into the state file since: those are the newer ones)
            if x.convo.msgs.is_empty() { x.convo.msgs = k.rows.iter().map(|r| r.1.clone()).collect::<Vec<_>>().into(); }
            self.kept.insert(x.id.clone(), k);
        }
        Ok(())
    }
    /// Write what changed since the last save.
    pub fn save(&mut self, mut s: Saved) {
        #[cfg(test)] { self.wrote = Wrote::default(); }
        let mut lists: Vec<(String, Msgs)> = vec![];
        for x in s.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()) { lists.push((x.id.clone(), std::mem::take(&mut x.convo.msgs))); }
        if self.save_msgs(&lists).is_err() {
            // no database: the messages stay in the state file, as before 0.18.1
            for (x, (_, m)) in s.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()).zip(&lists) { x.convo.msgs = m.tail(KEEP).iter().map(slim_msg).collect(); }
        }
        let Ok(t) = serde_json::to_string(&s) else { return };
        let h = hash(&t);
        if self.json != Some(h) && super::store::write_state(&self.path, &t) { self.json = Some(h); #[cfg(test)] { self.wrote.json = true; } }
        // sessions that are gone, once the state file no longer names them
        let here: HashSet<&String> = lists.iter().map(|x| &x.0).collect();
        let gone: Vec<String> = self.kept.keys().filter(|k| !here.contains(k)).cloned().collect();
        if let Some(db) = self.db.as_ref().filter(|_| self.json == Some(h)) { for g in gone { if db.execute("DELETE FROM msgs WHERE sid = ?1", [&g]).is_ok() { self.kept.remove(&g); } } }
    }
    fn save_msgs(&mut self, lists: &[(String, Msgs)]) -> rusqlite::Result<()> {
        let Some(db) = self.db.as_mut() else { return Err(rusqlite::Error::InvalidQuery) };
        // (nothing changed: not even a transaction)
        let mut todo: Vec<(usize, Kept, Vec<(i64, String)>, Vec<i64>)> = vec![];
        for (n, (sid, list)) in lists.iter().enumerate() {
            let old = self.kept.get(sid);
            let from = list.len().saturating_sub(KEEP); let want = &list.shared()[from..];
            let same_at = |base: i64| old.is_some_and(|k| k.rows.len() == want.len() && k.rows.iter().zip(want).enumerate().all(|(j, (r, m))| r.0 == base + (from + j) as i64 && Arc::ptr_eq(&r.1, m)));
            if old.map_or(want.is_empty(), |k| same_at(k.base)) { continue }
            // each message as it is kept: known by its pointer, else written out
            let mut texts: Vec<Option<(String, u64)>> = Vec::with_capacity(want.len());
            let by_ptr: HashMap<*const Msg, u64> = old.map(|k| k.rows.iter().map(|r| (Arc::as_ptr(&r.1), r.2)).collect()).unwrap_or_default();
            let hashes: Vec<u64> = want.iter().map(|m| match by_ptr.get(&Arc::as_ptr(m)) { Some(h) => { texts.push(None); *h } None => { let t = serde_json::to_string(&slim_msg(m)).unwrap_or_default(); let h = hash(&t); texts.push(Some((t, h))); h } }).collect();
            // the same messages in another place (the whole transcript read again, the first ones dropped): they keep
            // their keys, only the new ones are written
            let mut base = old.map(|k| k.base).unwrap_or(0);
            if let Some(k) = old && let Some(last) = k.rows.iter().rev().find(|r| hashes.contains(&r.2)) && let Some(j) = hashes.iter().rposition(|h| *h == last.2) { base = last.0 - (from + j) as i64; }
            let had: HashMap<i64, u64> = old.map(|k| k.rows.iter().map(|r| (r.0, r.2)).collect()).unwrap_or_default();
            let (mut put, mut rows) = (vec![], std::collections::VecDeque::with_capacity(want.len()));
            for (j, m) in want.iter().enumerate() {
                let key = base + (from + j) as i64;
                if had.get(&key) != Some(&hashes[j]) { let t = match texts[j].take() { Some((t, _)) => t, None => serde_json::to_string(&slim_msg(m)).unwrap_or_default() }; put.push((key, t)); }
                rows.push_back((key, m.clone(), hashes[j]));
            }
            let (lo, hi) = (base + from as i64, base + list.len() as i64);
            let del: Vec<i64> = had.keys().copied().filter(|k| *k < lo || *k >= hi).collect();
            todo.push((n, Kept { base, rows }, put, del));
        }
        if todo.is_empty() { return Ok(()) }
        if todo.iter().any(|t| !t.2.is_empty() || !t.3.is_empty()) {
            let tx = db.transaction()?;
            {
                let mut ins = tx.prepare_cached("INSERT INTO msgs(sid, i, m) VALUES(?1, ?2, ?3) ON CONFLICT(sid, i) DO UPDATE SET m = excluded.m")?;
                let mut out = tx.prepare_cached("DELETE FROM msgs WHERE sid = ?1 AND i = ?2")?;
                for (n, _, put, del) in &todo {
                    let sid = &lists[*n].0;
                    for (k, t) in put { ins.execute(params![sid, k, t])?; #[cfg(test)] { self.wrote.rows += 1; } }
                    for k in del { out.execute(params![sid, k])?; }
                }
            }
            tx.commit()?;
        }
        for (n, k, _, _) in todo { self.kept.insert(lists[n].0.clone(), k); }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::store::{self, Session};
    fn dir(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-chatstore-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn text(t: String) -> Msg { Msg::Text { text: t, streaming: false, open: false } }
    fn state(sessions: usize, msgs: usize) -> Saved {
        let mut s = Saved::default();
        s.projects.push(serde_json::from_value(serde_json::json!({ "id": "p", "name": "shop", "root": "/x/shop", "color": "#7aa2ff" })).unwrap());
        for i in 0..sessions { let mut x = Session { id: format!("s{i}"), title: format!("Session {i}"), ..Default::default() }; x.convo.msgs = (0..msgs).map(|k| text(format!("message {k} of {i} {}", "word ".repeat(200)))).collect(); s.projects[0].sessions.push(x); }
        s
    }
    fn open(p: &Path) -> (Saved, Saver) { let mut s = store::load_file(p, || None); let v = Saver::open(p, &mut s); (s, v) }
    fn texts(s: &Saved, i: usize) -> Vec<String> { s.projects[0].sessions[i].convo.msgs.iter().map(|m| match m { Msg::Text { text, .. } | Msg::User { text, .. } => text.clone(), _ => String::new() }).collect() }

    /// The bug: 2 GB written in four minutes while Claude worked. A word added to one message writes that message
    /// again and nothing else: no other message, not the state file.
    #[test]
    fn a_streamed_word_writes_its_own_message_only() {
        let d = dir("word"); let p = d.join("state.json");
        store::save_to(&p, &state(12, 150));
        let (mut s, mut v) = open(&p);
        v.save(s.clone()); assert_eq!(v.wrote, Wrote { rows: 12 * 150, json: true }, "an older Tern's state moves over once");
        v.save(s.clone()); assert_eq!(v.wrote, Wrote::default(), "nothing changed: nothing is written");
        s.projects[0].sessions[3].convo.msgs.push(Msg::Text { text: "Let me".into(), streaming: true, open: true });
        v.save(s.clone()); assert_eq!(v.wrote, Wrote { rows: 1, json: false });
        for w in [" look", " at", " it"] {
            if let Some(Msg::Text { text, .. }) = s.projects[0].sessions[3].convo.msgs.last_mut() { text.push_str(w); }
            v.save(s.clone()); assert_eq!(v.wrote, Wrote { rows: 1, json: false }, "{w}");
        }
        // what is on disk now is all of it, with no more saves (a crash here loses nothing)
        let (back, _) = open(&p);
        assert_eq!(texts(&back, 3).len(), 151); assert_eq!(texts(&back, 3)[150], "Let me look at it");
        assert_eq!(texts(&back, 0), texts(&s, 0));
        assert!(matches!(back.projects[0].sessions[3].convo.msgs.last(), Some(Msg::Text { streaming: false, open: false, .. })));
        assert!(std::fs::metadata(&p).unwrap().len() < 20_000, "the state file has no messages");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A long conversation keeps its last 200 messages, reads the same after a restart, and the whole transcript read
    /// again at start (longer, the same end) writes nothing.
    #[test]
    fn the_last_messages_are_kept_across_restarts() {
        let d = dir("restart"); let p = d.join("state.json");
        store::save_to(&p, &state(1, 0));
        let (mut s, mut v) = open(&p);
        for i in 0..450 { s.projects[0].sessions[0].convo.msgs.push(text(format!("m{i}"))); if i % 60 == 0 { v.save(s.clone()); } }
        v.save(s.clone()); drop(v);
        let (mut b, mut v) = open(&p);
        assert_eq!(texts(&b, 0), (250..450).map(|i| format!("m{i}")).collect::<Vec<_>>());
        b.projects[0].sessions[0].convo.msgs = (0..450).map(|i| text(format!("m{i}"))).collect();
        v.save(b.clone()); assert_eq!(v.wrote.rows, 0, "the same messages");
        b.projects[0].sessions[0].convo.msgs.push(text("new".into()));
        v.save(b.clone()); assert_eq!(v.wrote.rows, 1);
        // a rewind: the end goes; a session closed: its messages go with it
        b.projects[0].sessions[0].convo.msgs.truncate(300);
        v.save(b.clone()); drop(v);
        let (mut c, mut v) = open(&p); assert_eq!(texts(&c, 0).last().unwrap(), "m299"); assert_eq!(texts(&c, 0).len(), 200);
        c.projects[0].sessions.clear(); v.save(c); drop(v);
        assert_eq!(Connection::open(db_path(&p)).unwrap().query_row("SELECT count(*) FROM msgs", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// An older Tern opened in between wrote its messages into the state file: those are shown and kept.
    #[test]
    fn messages_of_an_older_tern_win() {
        let d = dir("older"); let p = d.join("state.json");
        store::save_to(&p, &state(1, 3)); let (s, mut v) = open(&p); v.save(s.clone()); drop(v);
        let mut old = s; old.projects[0].sessions[0].convo.msgs.push(text("from 0.18.0".into())); store::save_to(&p, &old);
        let (s, mut v) = open(&p); assert_eq!(texts(&s, 0).len(), 4); v.save(s); assert_eq!(v.wrote, Wrote { rows: 1, json: true }); drop(v);
        assert_eq!(texts(&open(&p).0, 0).last().unwrap(), "from 0.18.0");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A database that cannot be read is kept aside and the state still opens; a folder where none can be made keeps the
    /// messages in the state file; a state file that cannot be read takes its messages aside with it.
    #[test]
    fn nothing_is_lost_when_a_file_is_broken() {
        let d = dir("broken"); let p = d.join("state.json");
        store::save_to(&p, &state(1, 3)); let (s, mut v) = open(&p); v.save(s.clone()); drop(v);
        std::fs::write(db_path(&p), b"not a database at all, but long enough to be read as one............................................").unwrap();
        for e in ["-wal", "-shm"] { let mut f = db_path(&p).into_os_string(); f.push(e); let _ = std::fs::remove_file(f); }
        let (b, mut v) = open(&p); assert_eq!((b.projects[0].sessions.len(), texts(&b, 0).len()), (1, 0));
        v.save(s.clone()); drop(v); assert_eq!(texts(&open(&p).0, 0).len(), 3, "a new database takes over");
        assert!(std::fs::read_dir(&d).unwrap().flatten().any(|e| e.file_name().to_string_lossy().contains("unreadable")), "the old one is kept");
        // no database possible (a folder is in its place)
        let p2 = d.join("other.json"); std::fs::create_dir_all(db_path(&p2).join("x")).unwrap();
        let mut one = state(1, 3); let mut v = Saver { path: p2.clone(), db: None, kept: HashMap::new(), json: None, wrote: Wrote::default() }; v.save(one.clone());
        one.projects[0].sessions[0].convo.msgs.push(text("four".into())); v.save(one);
        assert_eq!(texts(&store::load_file(&p2, || None), 0).len(), 4);
        // the state file broken: its messages are kept next to it
        std::fs::write(&p, b"{broken").unwrap(); let _ = store::load_file(&p, || None);
        assert!(!db_path(&p).exists()); assert_eq!(std::fs::read_dir(&d).unwrap().flatten().filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.contains("unreadable") && n.ends_with(".chats.db") }).count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
