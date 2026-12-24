//! (0.18.1) How this window's state is written: only what changed.
//!
//! Before, one changed word in one conversation wrote the whole state again (every message of every session of every
//! project, 8 MB for a few weeks of work), each second Claude worked: 2 GB in four minutes. Now `state.json` has the
//! projects, settings and sessions without their messages, and is written only when it reads differently; the messages
//! are rows of a small SQLite database beside it (`state.chats.db`), one row a message,
//! and a save writes the rows of the messages that changed (`core/msgs.rs`: the same pointer is the same message).
//!
//! Nothing is lost at a quit or a crash: each save is one transaction, written before the `state.json` that names its
//! sessions; the rows of a session that is gone go after it. The rules:
//! - An older Tern's state (messages inside `state.json`) opens as it is and moves over at the first save: the file is
//!   kept once as `state.before-0.18.1.json` (for 30 days, longer beside a damaged file: `retire`), and the messages are on the disk itself before `state.json` goes without.
//! - Messages found in `state.json` win (an older Tern wrote them last). What only the database has then (or the rows
//!   of sessions the state does not name, or of one that comes back when the state file was lost) is written to
//!   `state.older-chats-<time>.json` before it is taken out.
//! - A chat the person closed is copied nowhere, and goes out of what Tern reads and writes (what was kept once before
//!   the update, `state.before-0.18.1.json`, and a damaged database put aside stay as they are): `state.json` names it as closed (`Saved::closed`) until its rows are
//!   out, so a crash in between copies nothing, and it goes out of the older-chats files too (an empty one is removed).
//! - What stands in a chat's message box and was not sent is a row of its own there (`drafts`), written like the
//!   messages: only the one that changed, about a second after it was typed (`Workspace::drafts_due`), in one step with
//!   the message it became when it is sent. It goes when it is sent or cleared; one of a chat that is not open stays as
//!   long as `Saved::unsent` names the chat. Pictures in the box are data, not kept.
//! - A message only a newer Tern knows is no damage: its place shows a line, and it is kept as that Tern wrote it.
//! - A damaged database is kept aside whole; a conversation is read complete or not at all (Claude Code's transcripts
//!   bring it back). One that cannot be used now (locked, a disk error) stays as it is, and the messages go into
//!   `state.json` meanwhile, as before 0.18.1, and what is typed and not sent too (`Saved::texts`). The person is told.
//! - One Tern writes it: the lock on `state.lock` is held as long as the process runs. One that is quitting says so in
//!   that file, and the next one waits for it (core/instance.rs).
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
/// Only this person can read it (0600).
pub fn private(p: &Path) { use std::os::unix::fs::PermissionsExt; if p.is_file() { let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600)); } }
/// The state an older Tern left, as it was before its messages moved (kept once: the way back to that Tern).
pub fn before_path(p: &Path) -> PathBuf { p.with_extension("before-0.18.1.json") }

/// This process holds the state file `p` (its projects and conversations), until it ends; false: another Tern does.
/// (No lock possible, as on some network disks: it counts as held, as before.)
pub fn hold(p: &Path) -> bool {
    use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    if held.iter().any(|h| h.0 == p) { return true }
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(p.with_extension("lock")) else { return true };
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 && std::io::Error::last_os_error().kind() == std::io::ErrorKind::WouldBlock { return false }
    let _ = f.set_len(0); // (the one before said it was quitting)
    held.push((p.to_path_buf(), f)); true
}
static HELD: std::sync::Mutex<Vec<(PathBuf, std::fs::File)>> = std::sync::Mutex::new(vec![]);
const QUITTING: &str = "quitting";
/// This Tern is quitting: one started now waits until it has ended, however long the last save takes.
pub fn quitting() { use std::os::unix::fs::FileExt; for (_, f) in HELD.lock().unwrap_or_else(|e| e.into_inner()).iter() { let _ = f.write_all_at(QUITTING.as_bytes(), 0); } }
/// The Tern that holds the state file `p` is quitting.
pub fn is_quitting(p: &Path) -> bool { std::fs::read_to_string(p.with_extension("lock")).is_ok_and(|t| t == QUITTING) }

/// One conversation as the database has it: its messages, each under its key (keys go up by one; the first message of
/// the conversation in memory has key `base`), with the hash of what was written.
#[derive(Default)]
struct Kept { base: i64, rows: std::collections::VecDeque<(i64, Arc<Msg>, u64)> }

/// Writes one window's state. One at a time (the window keeps it behind a lock: the second's save and the one at quit).
pub struct Saver {
    path: PathBuf, db: Option<Connection>, kept: HashMap<String, Kept>, json: Option<u64>,
    /// the sessions the last state had, and the ones closed since whose messages are not out of every file yet
    named: HashSet<String>, closed: Vec<String>,
    /// what stands in the message boxes, not sent (chat → text), and the chats whose text is not written yet
    drafts: HashMap<String, String>, typed: HashSet<String>,
    /// the state file on disk has messages: they must be on the disk elsewhere before it goes without them
    in_json: bool,
    /// it has texts typed and not sent (`Saved::texts`): older than the next ones the database takes, so they go from it then
    told_json: bool,
    /// a database made anew: on the disk itself at its first save
    seal: bool,
    /// another Tern has these files: nothing is written
    other: bool,
    /// the newest snapshot saved (an older one that comes late is dropped)
    last: u64,
    #[cfg(test)] pub wrote: Wrote,
    #[cfg(test)] pub wrote_drafts: usize,
}
/// (tests) What the last save wrote.
#[cfg(test)] #[derive(Default, Debug, PartialEq, Clone, Copy)] pub struct Wrote { pub rows: usize, pub json: bool }
/// (tests) Where a move is cut off, as by a crash.
#[cfg(test)] thread_local! { static CUT: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") }; }
#[cfg(test)] fn cut(step: &str) -> bool { CUT.with(|c| c.get() == step) }
#[cfg(not(test))] #[inline(always)] fn cut(_: &str) -> bool { false }

fn hash(t: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); h.finish() }
/// The file itself is damaged (or is no database, or a row does not read): never a lock, a full disk or a disk error.
fn damaged(e: &rusqlite::Error) -> bool {
    use rusqlite::{Error::*, ErrorCode};
    match e { SqliteFailure(f, _) => matches!(f.code, ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase), FromSqlConversionFailure(..) | Utf8Error(..) | InvalidColumnType(..) | IntegralValueOutOfRange(..) => true, _ => false }
}
fn unreadable(why: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> rusqlite::Error { rusqlite::Error::FromSqlConversionFailure(1, rusqlite::types::Type::Text, why.into()) }
fn connect(p: &Path) -> rusqlite::Result<Connection> {
    // (made here first: SQLite gives its -wal and -shm files the database's own mode)
    { use std::os::unix::fs::OpenOptionsExt; let _ = std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(p); }
    for end in ["", "-wal", "-shm"] { let mut f = p.as_os_str().to_owned(); f.push(end); private(Path::new(&f)); }
    let c = Connection::open(p)?;
    c.busy_timeout(std::time::Duration::from_secs(5))?; // (another program reads it: a backup, a database app)
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA cache_size=-512; CREATE TABLE IF NOT EXISTS msgs(sid TEXT NOT NULL, i INTEGER NOT NULL, m TEXT NOT NULL, PRIMARY KEY(sid, i)) WITHOUT ROWID; CREATE TABLE IF NOT EXISTS drafts(sid TEXT PRIMARY KEY, t TEXT NOT NULL) WITHOUT ROWID;")?;
    Ok(c)
}
/// The message a row has. One only a newer Tern knows is whole too (`Msg::Newer`); one with no kind at all is damage.
fn message(t: &str) -> rusqlite::Result<Arc<Msg>> {
    match serde_json::from_str::<Msg>(t) { Ok(Msg::Newer(v)) if !v["kind"].is_string() => Err(unreadable("no message")), Ok(m) => Ok(Arc::new(m)), Err(e) => Err(unreadable(e)) }
}
/// The messages (their texts) the database has of a conversation and `list` does not.
fn only_there(k: &Kept, texts: Vec<String>, list: &Msgs) -> Vec<String> {
    let mine: Vec<Msg> = list.iter().map(slim_msg).collect();
    let as_text: HashSet<String> = mine.iter().filter_map(|m| serde_json::to_string(m).ok()).collect();
    k.rows.iter().zip(texts).filter(|(r, t)| !as_text.contains(t) && !mine.contains(&r.1)).map(|(_, t)| t).collect()
}
/// One conversation: all of it, or the error (a row that does not read, or one missing in between).
fn read_one(db: &Connection, sid: &str) -> rusqlite::Result<(Kept, Vec<String>)> {
    let (mut k, mut texts) = (Kept::default(), vec![]);
    let mut q = db.prepare_cached("SELECT i, m FROM msgs WHERE sid = ?1 ORDER BY i")?;
    let mut rows = q.query([sid])?;
    while let Some(r) = rows.next()? {
        let (i, t) = (r.get::<_, i64>(0)?, r.get::<_, String>(1)?);
        if k.rows.back().is_some_and(|b| b.0 + 1 != i) { return Err(unreadable("a message is missing")) }
        k.rows.push_back((i, message(&t)?, hash(&t))); texts.push(t);
    }
    k.base = k.rows.front().map_or(0, |r| r.0);
    Ok((k, texts))
}
/// The conversations the database has (their ids; a step of the index each, not every row).
fn sids(db: &Connection) -> rusqlite::Result<Vec<String>> {
    let (mut v, mut at) = (vec![], String::new());
    let mut q = db.prepare("SELECT min(sid) FROM msgs WHERE sid > ?1")?;
    while let Some(n) = q.query_row([&at], |r| r.get::<_, Option<String>>(0))? { v.push(n.clone()); at = n; }
    Ok(v)
}
/// The chats the state knows: open, or kept for the text in their box.
fn named(s: &Saved) -> impl Iterator<Item = &str> { s.projects.iter().flat_map(|p| &p.sessions).chain(s.unsent.iter().map(|u| &u.session)).map(|x| x.id.as_str()) }
/// The way back to the Tern before (`before_path`) goes 30 days after it was made: it also has chats closed since.
/// (Asked only after the state and the database read well. The older chats and a damaged database kept aside always
/// stay, and so does this copy as long as one of those is there: it may have what that start could not read.)
fn retire(path: &Path, now: std::time::SystemTime) {
    let f = before_path(path);
    let hurt = path.parent().and_then(|d| std::fs::read_dir(d).ok()).is_none_or(|mut d| d.any(|e| e.is_ok_and(|e| e.file_name().to_string_lossy().starts_with("state.unreadable-"))));
    if hurt { return }
    if std::fs::metadata(&f).and_then(|m| m.modified()).is_ok_and(|made| now.duration_since(made).is_ok_and(|d| d.as_secs() >= 30 * 86_400)) { let _ = std::fs::remove_file(f); }
}
/// Conversations that were not read: one on another machine is read again from Claude's transcript there.
fn again(s: &mut Saved) { for x in s.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()).filter(|x| x.convo.msgs.is_empty()) { x.remote_rev = 0; } }
/// Messages about to go out of the database: whose, and their texts.
#[derive(Default)]
struct Older { sid: String, title: String, msgs: Vec<String>, /** typed, not sent */ draft: String }
/// What goes out of the database of `path` without being in the state, in a file of its own.
fn keep_older(path: &Path, list: &[Older]) -> bool {
    if list.is_empty() { return true }
    let v: Vec<serde_json::Value> = list.iter().map(|o| serde_json::json!({ "id": o.sid, "title": o.title, "unsent": o.draft, "msgs": o.msgs.iter().filter_map(|t| serde_json::from_str::<serde_json::Value>(t).ok()).collect::<Vec<_>>() })).collect();
    let name = |t: u64| path.with_extension(format!("older-chats-{t}.json"));
    let to = (super::claude::now_ms()..).map(name).find(|f| !f.exists()).unwrap_or_else(|| name(0)); // (never over another one)
    super::store::write_private(&to, serde_json::Value::from(v).to_string().as_bytes(), true).is_ok()
}
/// The chats `closed` out of those files (one with nothing left is removed). false: one could not be changed now.
fn older_without(path: &Path, closed: &[String]) -> bool {
    let (Some(dir), Some(stem)) = (path.parent(), path.file_stem()) else { return true };
    let start = format!("{}.older-chats-", stem.to_string_lossy());
    let Ok(rd) = std::fs::read_dir(dir) else { return true };
    rd.flatten().filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.starts_with(&start) && n.ends_with(".json") }).map(|e| e.path()).all(|f| {
        let Some(mut v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<Vec<serde_json::Value>>(&b).ok()) else { return true };
        let n = v.len(); v.retain(|x| !x["id"].as_str().is_some_and(|i| closed.iter().any(|c| c == i)));
        if v.len() == n { return true }
        if v.is_empty() { std::fs::remove_file(&f).is_ok() } else { super::store::write_private(&f, serde_json::Value::from(v).to_string().as_bytes(), true).is_ok() }
    })
}

impl Saver {
    /// The state `s` (just read from `path`) with its conversations, and the saver that goes on from there. `well`: `s`
    /// is what the file says (never remove what a state that was not read does not name).
    pub fn open(path: &Path, s: &mut Saved, well: bool) -> Saver {
        let f = db_path(path);
        let in_json = s.projects.iter().flat_map(|p| &p.sessions).any(|x| !x.convo.msgs.is_empty());
        let mut me = Saver { path: path.to_path_buf(), db: None, kept: HashMap::new(), json: None, named: s.projects.iter().flat_map(|p| &p.sessions).map(|x| x.id.clone()).collect(), closed: std::mem::take(&mut s.closed), drafts: HashMap::new(), typed: HashSet::new(), in_json, told_json: false, seal: false, other: false, last: 0, #[cfg(test)] wrote: Wrote::default(), #[cfg(test)] wrote_drafts: 0 };
        // (typed while the database could not be used: newer than what it has, and written into it at the next save)
        for (sid, t) in std::mem::take(&mut s.texts) { if !t.is_empty() { me.drafts.insert(sid.clone(), t); } me.typed.insert(sid); me.seal = true; me.told_json = true; }
        if !hold(path) {
            me.other = true; super::store::tell("These sessions are open in another Tern: changes here are not saved".into());
            if let Ok(db) = Connection::open_with_flags(&f, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY) { let _ = db.busy_timeout(std::time::Duration::from_secs(2)); me.db = Some(db); let _ = me.read(s, false); me.db = None; }
            return me
        }
        private(path);
        match connect(&f).and_then(|db| { me.db = Some(db); me.read(s, well) }) {
            Ok(older) => {
                // an older Tern's state: kept as it is, once, before its messages move
                let first = me.in_json && !before_path(path).exists() && me.db.as_ref().is_some_and(|db| db.query_row("SELECT count(*) FROM (SELECT 1 FROM msgs LIMIT 1)", [], |r| r.get::<_, i64>(0)).is_ok_and(|n| n == 0));
                let kept = !first || std::fs::read(path).and_then(|b| super::store::write_private(&before_path(path), &b, true)).is_ok();
                // (what could not be saved elsewhere stays where it is: the database is left alone, this run)
                if !kept || !keep_older(path, &older) { me.db = None; me.kept.clear(); return me }
                if cut("kept") { return me }
                let here: HashSet<&str> = s.projects.iter().flat_map(|p| &p.sessions).map(|x| x.id.as_str()).collect();
                if let Some(db) = &me.db { for o in older.iter().filter(|o| !here.contains(o.sid.as_str())) { let _ = db.execute("DELETE FROM msgs WHERE sid = ?1", [&o.sid]); let _ = db.execute("DELETE FROM drafts WHERE sid = ?1", [&o.sid]); } }
                me.forget();
                if well { retire(path, std::time::SystemTime::now()); }
            }
            // kept aside, never written over; what was read goes into a new one now, not at the first change
            Err(e) if damaged(&e) => { again(s); me.renew(); me.save(s.clone()); }
            Err(e) => { again(s); me.db = None; me.kept.clear(); super::store::tell(format!("The saved chats cannot be opened now ({e}). They are safe: start Tern again to retry")); }
        }
        me
    }
    /// The conversations into `s`. A conversation that does not read stays empty (Claude's transcript brings it back,
    /// here or on its machine), the others are read all the same; the error is then given back, a damaged file first.
    /// Ok: what the state does not have and will go out of the database.
    fn read(&mut self, s: &mut Saved, well: bool) -> rusqlite::Result<Vec<Older>> {
        let Some(db) = &self.db else { return Ok(vec![]) };
        let (mut older, mut bad): (Vec<Older>, Option<rusqlite::Error>) = (vec![], None);
        let mut fail = |e: rusqlite::Error| if bad.as_ref().is_none_or(|b| !damaged(b)) { bad = Some(e); };
        for x in s.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()) {
            let (k, texts) = match read_one(db, &x.id) { Ok(k) => k, Err(e) => { fail(e); continue } };
            if k.rows.is_empty() { continue }
            if x.convo.msgs.is_empty() { x.convo.msgs = k.rows.iter().map(|r| r.1.clone()).collect::<Vec<_>>().into(); }
            else {
                // an older Tern wrote its messages into the state file since: those are the newer ones
                let only = only_there(&k, texts, &x.convo.msgs);
                if !only.is_empty() { older.push(Older { sid: x.id.clone(), title: x.title.clone(), msgs: only, ..Default::default() }); x.remote_rev = 0; }
            }
            self.kept.insert(x.id.clone(), k);
        }
        // conversations of sessions the state does not name (the state file was lost, an older Tern's visit); the ones
        // the person closed just go
        if well { match sids(db) { Err(e) => fail(e), Ok(all) => {
            let here: HashSet<&str> = s.projects.iter().flat_map(|p| &p.sessions).map(|x| x.id.as_str()).collect();
            for sid in all.into_iter().filter(|x| !here.contains(x.as_str()) && !self.closed.contains(x)) { match read_one(db, &sid) { Ok((_, msgs)) => older.push(Older { sid, msgs, ..Default::default() }), Err(e) => fail(e) } }
        } } }
        // what was not sent: of the open chats, and of those kept for it
        match db.prepare("SELECT sid, t FROM drafts").and_then(|mut q| q.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?.collect::<rusqlite::Result<Vec<_>>>()) {
            Err(e) => fail(e),
            Ok(all) => for (sid, t) in all {
                if self.typed.contains(&sid) { continue }
                if named(s).any(|x| x == sid) { self.drafts.insert(sid, t); }
                else if self.closed.contains(&sid) { self.typed.insert(sid); }
                else if well { match older.iter_mut().find(|o| o.sid == sid) { Some(o) => o.draft = t, None => older.push(Older { sid, draft: t, ..Default::default() }) } }
            }
        }
        match bad { Some(e) => Err(e), None => Ok(older) }
    }
    /// What stands in the message boxes, not sent (chat → text).
    pub fn drafts(&self) -> HashMap<String, String> { self.drafts.clone() }
    /// What was typed since: the chats and what stands in their boxes now (empty: sent or cleared).
    fn take(&mut self, drafts: Vec<(String, String)>) {
        for (sid, t) in drafts {
            if self.drafts.get(&sid).map_or("", |x| x) == t { continue }
            if t.is_empty() { self.drafts.remove(&sid); } else { self.drafts.insert(sid.clone(), t); }
            self.typed.insert(sid);
        }
    }
    /// The closed chats out of the database and the older-chats files (what cannot go now goes at a later save).
    fn forget(&mut self) {
        let Some(db) = self.db.as_ref().filter(|_| !self.closed.is_empty()) else { return };
        let files = older_without(&self.path, &self.closed); let kept = &mut self.kept;
        self.closed.retain(|g| { let out = db.execute("DELETE FROM msgs WHERE sid = ?1", [g]).is_ok(); if out { kept.remove(g); } !(out && files) });
    }
    /// The damaged database kept aside as it is, and a new one in its place.
    fn renew(&mut self) {
        if let Some(db) = self.db.take() { let _ = db.set_db_config(rusqlite::config::DbConfig::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, true); }
        self.kept.clear(); self.seal = true; self.typed.extend(self.drafts.keys().cloned());
        let to = self.path.with_file_name(format!("state.unreadable-{}.json", super::claude::now_ms())); move_aside(&self.path, &to);
        let f = db_path(&self.path);
        if f.exists() { super::store::tell(format!("Some chats could not be read; Claude's history brings them back. The file: {}", f.to_string_lossy())); return } // (it could not be moved: left alone)
        super::store::tell(format!("Some chats could not be read; Claude's history brings them back. The file was kept: {}", db_path(&to).to_string_lossy()));
        self.db = connect(&f).ok();
    }
    /// (tests) The state file has older texts, as after a time without the database; whether it still has.
    #[cfg(test)] pub fn older_texts(&mut self) { self.told_json = true; self.json = None; }
    #[cfg(test)] pub fn has_older_texts(&self) -> bool { self.told_json }
    /// Everything in the database on the disk itself (a power loss keeps it), its -wal file emptied into it.
    fn seal(&self) -> rusqlite::Result<()> {
        let Some(db) = &self.db else { return Err(rusqlite::Error::InvalidQuery) };
        db.execute_batch("PRAGMA synchronous=FULL; PRAGMA fullfsync=ON; PRAGMA checkpoint_fullfsync=ON;")?;
        let busy = db.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get::<_, i64>(0));
        db.execute_batch("PRAGMA synchronous=NORMAL; PRAGMA fullfsync=OFF; PRAGMA checkpoint_fullfsync=OFF;")?;
        if busy? != 0 { return Err(rusqlite::Error::InvalidQuery) }
        self.path.parent().map_or(Ok(()), super::store::sync_dir).map_err(|_| rusqlite::Error::InvalidQuery)
    }
    /// Write snapshot number `n` (they are numbered as they are taken), unless a newer one is written already: one that
    /// waited in the background never puts an older state over the one saved at quit. `s` None: only what stands in the
    /// message boxes (`drafts`) changed. false: that could not be written (the database is damaged or cannot be used), or
    /// the state file still has older ones; everything is to be saved now.
    pub fn save_at(&mut self, n: u64, s: Option<Saved>, drafts: Vec<(String, String)>) -> bool {
        if n < self.last || self.other { return true }
        self.last = n; self.take(drafts);
        match s { Some(s) => { self.save(s); true } None => { #[cfg(test)] { self.wrote = Wrote::default(); self.wrote_drafts = 0; } self.save_msgs(&[]).is_ok() && !self.told_json } }
    }
    /// Write what changed since the last save.
    pub fn save(&mut self, mut s: Saved) {
        #[cfg(test)] { self.wrote = Wrote::default(); self.wrote_drafts = 0; }
        if self.other { return }
        let mut lists: Vec<(String, Msgs)> = vec![];
        for x in s.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()) { lists.push((x.id.clone(), std::mem::take(&mut x.convo.msgs))); }
        // (text not sent goes with its chat, unless the chat is kept for it)
        let gone: Vec<String> = { let here: HashSet<&str> = lists.iter().map(|l| l.0.as_str()).chain(s.unsent.iter().map(|u| u.session.id.as_str())).collect(); self.drafts.keys().filter(|k| !here.contains(k.as_str())).cloned().collect() };
        for g in gone { self.drafts.remove(&g); self.typed.insert(g); }
        let mut done = self.put(&lists);
        // damaged while Tern runs: kept aside, and everything goes into a new one
        if done.as_ref().is_err_and(damaged) { self.renew(); done = self.put(&lists); }
        if cut("written") || cut("moved") { return }
        let in_json = done.is_err() && lists.iter().any(|l| !l.1.is_empty());
        if done.is_err() {
            // no database: the messages stay in the state file, as before 0.18.1
            for (x, (_, m)) in s.projects.iter_mut().flat_map(|p| p.sessions.iter_mut()).zip(&lists) { x.convo.msgs = m.tail(KEEP).iter().map(slim_msg).collect(); }
            // (and what was typed or sent since; it is on the disk itself in the database before it goes from here)
            s.texts = self.typed.iter().map(|k| (k.clone(), self.drafts.get(k).cloned().unwrap_or_default())).collect(); self.seal = true;
        }
        // sessions that are gone since the last save: named as closed until their messages are out everywhere
        let here: HashSet<String> = lists.iter().map(|x| x.0.clone()).collect();
        for g in self.named.iter().chain(self.kept.keys()) { if !here.contains(g) && !self.closed.contains(g) { self.closed.push(g.clone()); } }
        self.closed.retain(|c| !here.contains(c)); self.named = here;
        s.closed = self.closed.clone();
        let Ok(t) = serde_json::to_string(&s) else { return };
        let h = hash(&t);
        if self.json != Some(h) && super::store::write_private(&self.path, t.as_bytes(), self.in_json && !in_json).is_ok() { self.json = Some(h); self.in_json = in_json; self.told_json = !s.texts.is_empty(); #[cfg(test)] { self.wrote.json = true; } }
        if cut("named") { return }
        // their messages go once the state file no longer has the sessions
        if self.json == Some(h) { self.forget(); }
    }
    /// The messages into the database; on the disk itself when the state file is about to go without them.
    fn put(&mut self, lists: &[(String, Msgs)]) -> rusqlite::Result<()> {
        self.save_msgs(lists)?;
        if cut("written") { return Err(rusqlite::Error::InvalidQuery) }
        if self.in_json || self.seal { self.seal()?; self.seal = false; }
        Ok(())
    }
    fn save_msgs(&mut self, lists: &[(String, Msgs)]) -> rusqlite::Result<()> {
        let Some(db) = self.db.as_mut() else { return Err(rusqlite::Error::InvalidQuery) };
        // a conversation's first write: what the database already has under its id (the state file was lost, and the
        // session came back from its machine) is where it goes on from, and what only is there is kept
        let (mut older, mut found) = (vec![], vec![]);
        for (sid, list) in lists.iter().filter(|(sid, l)| !l.is_empty() && !self.kept.contains_key(sid)) {
            let (k, texts) = read_one(db, sid)?; if k.rows.is_empty() { continue }
            let only = only_there(&k, texts, list);
            if !only.is_empty() { older.push(Older { sid: sid.clone(), msgs: only, ..Default::default() }); }
            found.push((sid.clone(), k));
        }
        if !keep_older(&self.path, &older) { return Err(rusqlite::Error::InvalidQuery) }
        self.kept.extend(found);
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
        if todo.is_empty() && self.typed.is_empty() { return Ok(()) }
        if !self.typed.is_empty() || todo.iter().any(|t| !t.2.is_empty() || !t.3.is_empty()) {
            let tx = db.transaction()?;
            {
                let mut ins = tx.prepare_cached("INSERT INTO msgs(sid, i, m) VALUES(?1, ?2, ?3) ON CONFLICT(sid, i) DO UPDATE SET m = excluded.m")?;
                let mut out = tx.prepare_cached("DELETE FROM msgs WHERE sid = ?1 AND i = ?2")?;
                for (n, _, put, del) in &todo {
                    let sid = &lists[*n].0;
                    for (k, t) in put { ins.execute(params![sid, k, t])?; #[cfg(test)] { self.wrote.rows += 1; } }
                    for k in del { out.execute(params![sid, k])?; }
                }
                for sid in &self.typed {
                    match self.drafts.get(sid) {
                        Some(t) => tx.prepare_cached("INSERT INTO drafts(sid, t) VALUES(?1, ?2) ON CONFLICT(sid) DO UPDATE SET t = excluded.t")?.execute(params![sid, t])?,
                        None => tx.prepare_cached("DELETE FROM drafts WHERE sid = ?1")?.execute([sid])?,
                    };
                    #[cfg(test)] { self.wrote_drafts += 1; }
                }
            }
            tx.commit()?;
            self.typed.clear();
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
    fn open(p: &Path) -> (Saved, Saver) { let mut s = store::load_file(p, || None); let v = Saver::open(p, &mut s, true); (s, v) }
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
        store::save_to(&p2, &state(1, 0)); let mut one = state(1, 3); let (_, mut v) = open(&p2); assert!(store::told().unwrap().contains("cannot be opened now")); v.save(one.clone());
        one.projects[0].sessions[0].convo.msgs.push(text("four".into())); v.save(one);
        assert_eq!(texts(&store::load_file(&p2, || None), 0).len(), 4);
        // the state file broken: its messages are kept next to it
        std::fs::write(&p, b"{broken").unwrap(); let _ = store::load_file(&p, || None);
        assert!(!db_path(&p).exists()); assert_eq!(std::fs::read_dir(&d).unwrap().flatten().filter(|e| { let n = e.file_name().to_string_lossy().to_string(); n.contains("unreadable") && n.ends_with(".chats.db") }).count(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn files(d: &Path) -> Vec<String> { let mut v: Vec<String> = std::fs::read_dir(d).unwrap().flatten().map(|e| e.file_name().to_string_lossy().to_string()).collect(); v.sort(); v }
    fn aside(d: &Path) -> Option<PathBuf> { files(d).into_iter().find(|n| n.starts_with("state.unreadable-") && n.ends_with(".chats.db")).map(|n| d.join(n)) }
    fn older(d: &Path) -> Vec<serde_json::Value> { files(d).into_iter().filter(|n| n.contains("older-chats")).flat_map(|n| serde_json::from_slice::<Vec<serde_json::Value>>(&std::fs::read(d.join(n)).unwrap()).unwrap()).collect() }
    /// The folder as a crash (or, `power`, a power loss that took what was not on the disk itself) leaves it.
    fn crash(d: &Path, name: &str, power: bool) -> PathBuf {
        let to = dir(name);
        for n in files(d) { if !(power && (n.ends_with("-wal") || n.ends_with("-shm"))) { std::fs::copy(d.join(&n), to.join(&n)).unwrap(); } }
        to
    }
    /// The review of 0.18.1: a damaged page cut a conversation short without a word, and new messages were then written
    /// over the rows that were not read. Every page of a database is damaged in turn: a conversation is there complete or
    /// not at all, the damaged file is kept as it was, the person is told, and what is written next reads back.
    #[test]
    fn a_damaged_page_never_cuts_a_conversation() {
        let d = dir("page"); let p = d.join("state.json");
        store::save_to(&p, &state(3, 25)); let (s, mut v) = open(&p); v.save(s.clone()); drop(v);
        let good = std::fs::read(db_path(&p)).unwrap(); let json = std::fs::read(&p).unwrap(); let page = 4096;
        let (mut hurt, mut whole) = (0, 0);
        for n in 0..good.len() / page { for fill in [0u8, 0xA5] {
            for f in files(&d) { let _ = std::fs::remove_file(d.join(f)); } let _ = store::told();
            let mut bad = good.clone(); bad[n * page..(n + 1) * page].fill(fill);
            std::fs::write(&p, &json).unwrap(); std::fs::write(db_path(&p), &bad).unwrap();
            let (mut b, mut v) = open(&p);
            let lost: Vec<usize> = (0..3).filter(|i| { let t = texts(&b, *i); if t.is_empty() { return true } assert_eq!(t, texts(&s, *i), "page {n}: cut"); false }).collect();
            if lost.is_empty() { whole += 1; continue }
            hurt += 1;
            assert_eq!(std::fs::read(aside(&d).unwrap_or_else(|| panic!("page {n}: kept aside"))).unwrap(), bad, "page {n}: as it was");
            assert!(store::told().is_some_and(|t| t.contains("could not be read")), "page {n}: told");
            // a crash right here loses none of those that were read, and new messages are written and read again
            assert_eq!((0..3).filter(|i| texts(&open(&p).0, *i).is_empty()).collect::<Vec<_>>(), lost);
            b.projects[0].sessions[lost[0]].convo.msgs.push(text("new".into())); v.save(b); drop(v);
            assert_eq!(texts(&open(&p).0, lost[0]), ["new"]);
        } }
        assert!(hurt > 20, "{hurt} damaged, {whole} not seen");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A row that does not read and one that is missing in the middle are damage too; damage met while Tern runs puts
    /// the file aside and everything into a new one.
    #[test]
    fn a_row_that_does_not_read_is_damage_and_so_is_one_met_later() {
        for sql in ["UPDATE msgs SET m = '{\"kind\":\"te' WHERE sid = 's0' AND i = 5", "DELETE FROM msgs WHERE sid = 's0' AND i = 5"] {
            let d = dir("row"); let p = d.join("state.json");
            store::save_to(&p, &state(2, 10)); let (s, mut v) = open(&p); v.save(s); drop(v);
            Connection::open(db_path(&p)).unwrap().execute(sql, []).unwrap();
            let (b, _v) = open(&p); assert_eq!((texts(&b, 0).len(), texts(&b, 1).len()), (0, 10)); assert!(aside(&d).is_some());
            let _ = std::fs::remove_dir_all(&d);
        }
        let d = dir("later"); let p = d.join("state.json");
        store::save_to(&p, &state(2, 40)); let (mut s, mut v) = open(&p); v.save(s.clone()); let _ = store::told();
        v.db.as_ref().unwrap().execute_batch("PRAGMA wal_checkpoint(TRUNCATE); PRAGMA cache_size=0; PRAGMA shrink_memory;").unwrap();
        { use std::os::unix::fs::FileExt; let f = std::fs::OpenOptions::new().write(true).open(db_path(&p)).unwrap(); let n = f.metadata().unwrap().len() / 4096; for i in 1..n { f.write_all_at(&[0xA5; 4096], i * 4096).unwrap(); } std::mem::forget(f); }
        s.projects[0].sessions[0].convo.msgs.push(text("later".into())); v.save(s.clone()); drop(v);
        assert!(aside(&d).is_some() && store::told().is_some());
        let b = open(&p).0; assert_eq!((texts(&b, 0), texts(&b, 1)), (texts(&s, 0), texts(&s, 1)), "nothing lost");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// The first move cut off at each step, by a crash and by a power loss: every message is there at the next start,
    /// and the older Tern's file is kept as it was, once.
    #[test]
    fn a_first_move_cut_off_anywhere_loses_nothing() {
        for step in ["kept", "written", "moved", "named", ""] { for power in [false, true] {
            let d = dir("cut"); let p = d.join("state.json");
            store::save_to(&p, &state(4, 60)); let was = std::fs::read(&p).unwrap();
            CUT.with(|c| c.set(step)); let (s, mut v) = open(&p); if step != "kept" { v.save(s.clone()); } CUT.with(|c| c.set(""));
            let c = crash(&d, "cut-after", power); drop(v); let q = c.join("state.json");
            assert_eq!(std::fs::read(before_path(&q)).unwrap(), was, "{step}: the older Tern's file");
            let (b, mut v) = open(&q); for i in 0..4 { assert_eq!(texts(&b, i), texts(&s, i), "cut at {step:?}, power {power}"); }
            v.save(b); drop(v); let b = open(&q).0; for i in 0..4 { assert_eq!(texts(&b, i), texts(&s, i)); }
            assert!(std::fs::metadata(&q).unwrap().len() < 5_000, "moved"); assert_eq!(std::fs::read(before_path(&q)).unwrap(), was, "kept once");
            assert!(older(&c).is_empty() && aside(&c).is_none(), "{step}: nothing was only in the database");
            for d in [d, c] { let _ = std::fs::remove_dir_all(&d); }
        } }
        // no safety copy possible: the messages stay in the state file
        let d = dir("nocopy"); let p = d.join("state.json"); store::save_to(&p, &state(1, 5));
        std::fs::create_dir_all(before_path(&p).with_extension("tmp")).unwrap();
        let (mut s, mut v) = open(&p); s.projects[0].sessions[0].convo.msgs.push(text("more".into())); v.save(s);
        assert_eq!(texts(&store::load_file(&p, || None), 0).len(), 6);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A healthy database another program has locked is never put aside: the messages go into the state file meanwhile,
    /// the person is told, and the next start has all of them.
    #[test]
    fn a_locked_database_stays_where_it_is() {
        let d = dir("locked"); let p = d.join("state.json");
        store::save_to(&p, &state(2, 5)); let (s, mut v) = open(&p); v.save(s.clone()); drop(v); let _ = store::told();
        let c = Connection::open(db_path(&p)).unwrap(); c.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; INSERT INTO msgs VALUES('x', 0, '{}'); DELETE FROM msgs WHERE sid = 'x'; COMMIT;").unwrap();
        let (mut b, mut v) = open(&p); assert!(texts(&b, 0).is_empty()); assert!(store::told().unwrap().contains("They are safe")); assert!(aside(&d).is_none());
        b.projects[0].sessions[0].convo.msgs.push(text("meanwhile".into())); v.save(b); drop(v); drop(c);
        let (b, mut v) = open(&p); assert_eq!((texts(&b, 0), texts(&b, 1)), (vec!["meanwhile".to_string()], texts(&s, 1)));
        // (what only the database had of the first one is in a file of its own before it goes)
        v.save(b); let o = older(&d); assert_eq!((o.len(), o[0]["id"].as_str(), o[0]["msgs"].as_array().unwrap().len()), (1, Some("s0"), 5));
        assert_eq!(texts(&open(&p).0, 0), ["meanwhile"]);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A visit to 0.18.0 and back: what it wrote is shown, and nothing that only the database had goes without being
    /// kept, the sessions it closed included. Leftover rows go once the state was read well, never before.
    #[test]
    fn a_visit_to_an_older_tern_loses_nothing() {
        let d = dir("visit"); let p = d.join("state.json");
        store::save_to(&p, &state(3, 4)); let (s, mut v) = open(&p); v.save(s); drop(v);
        // 0.18.0 reads the state without messages, writes some, and closes a session
        let mut old = store::load_file(&p, || None); assert!(texts(&old, 0).is_empty());
        old.projects[0].sessions[0].convo.msgs.push(text("written in 0.18.0".into())); old.projects[0].sessions.remove(1); store::save_to(&p, &old);
        let count = || Connection::open(db_path(&p)).unwrap().query_row("SELECT count(DISTINCT sid) FROM msgs", [], |r| r.get::<_, i64>(0)).unwrap();
        // a state that was not read (a new one in its place) removes nothing
        { let mut none = Saved::default(); drop(Saver::open(&p, &mut none, false)); assert_eq!(count(), 3); assert!(older(&d).is_empty()); }
        let (b, mut v) = open(&p); assert_eq!((texts(&b, 0), texts(&b, 1).len()), (vec!["written in 0.18.0".to_string()], 4));
        let mut o: Vec<(String, usize)> = older(&d).iter().map(|x| (x["id"].as_str().unwrap().to_string(), x["msgs"].as_array().unwrap().len())).collect(); o.sort();
        assert_eq!(o, [("s0".to_string(), 4), ("s1".to_string(), 4)]); assert_eq!(count(), 2, "the closed one's rows are gone");
        v.save(b); drop(v); let b = open(&p).0; assert_eq!((texts(&b, 0).len(), texts(&b, 1).len()), (1, 4)); assert_eq!(older(&d).len(), 2, "kept once");
        let _ = std::fs::remove_dir_all(&d);
    }
    fn rows(p: &Path, sid: &str) -> Vec<(i64, String)> { let c = Connection::open(db_path(p)).unwrap(); let mut q = c.prepare("SELECT i, m FROM msgs WHERE sid = ?1 ORDER BY i").unwrap(); q.query_map([sid], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().map(|x| x.unwrap()).collect() }
    /// (review) The state file is lost, the database is there, and a session on another machine comes back with the same
    /// id: its messages are never mixed with the rows it had, and what only they had is kept.
    #[test]
    fn a_session_that_comes_back_is_not_mixed_with_its_old_rows() {
        // (what its machine sends, and what of the old rows is not in it)
        let m = |i: usize| text(format!("m{i}")); let long = |r: std::ops::Range<usize>| r.map(m).collect::<Vec<_>>();
        for (back, only) in [(vec![text("other".into())], 6), ([long(4..6), vec![text("new".into())]].concat(), 4), (long(0..8), 0), (long(0..2), 4), (long(0..300), 0)] {
            let d = dir("back"); let p = d.join("state.json");
            let mut s = state(2, 0); for x in &mut s.projects[0].sessions { x.convo.msgs = long(0..6).into(); }
            store::save_to(&p, &s); let (s, mut v) = open(&p); v.save(s.clone()); drop(v);
            std::fs::remove_file(&p).unwrap();
            let mut n = Saved::default(); let mut v = Saver::open(&p, &mut n, false); assert_eq!(rows(&p, "s0").len(), 6);
            n.projects = s.projects.clone(); n.projects[0].sessions.truncate(1); n.projects[0].sessions[0].convo.msgs = back.clone().into();
            v.save(n.clone()); v.save(n.clone()); drop(v);
            let want: Vec<String> = back.iter().skip(back.len().saturating_sub(KEEP)).map(|m| serde_json::to_string(m).unwrap()).collect();
            assert_eq!(rows(&p, "s0").into_iter().map(|r| r.1).collect::<Vec<_>>(), want, "only its own");
            let o = older(&d); assert_eq!(o.iter().map(|x| x["msgs"].as_array().unwrap().len()).sum::<usize>(), only, "{o:?}"); assert!(o.len() <= 1, "kept once");
            // and it reads back whole; the one that did not come back was not closed by anyone: it is kept too
            let (b, _v) = open(&p); assert_eq!(texts(&b, 0).len(), want.len()); assert!(aside(&d).is_none());
            assert!(older(&d).iter().any(|x| x["id"] == "s1" && x["msgs"].as_array().unwrap().len() == 6));
            let _ = std::fs::remove_dir_all(&d);
        }
    }
    /// (review) A message only a newer Tern knows (it was opened in between) is no damage: the conversation is there with
    /// a line in its place, and it stays as the newer one wrote it, also when it moves or the file is made anew.
    #[test]
    fn a_message_of_a_newer_tern_is_not_damage() {
        let d = dir("newer"); let p = d.join("state.json");
        store::save_to(&p, &state(2, 10)); let (s, mut v) = open(&p); v.save(s); drop(v); let _ = store::told();
        let (a, b) = ("{\"kind\":\"canvas\",\"shapes\":[1,2]}", "{\"kind\":\"perm\",\"id\":\"x\",\"tool\":\"Bash\",\"input\":{},\"state\":\"later\"}");
        { let c = Connection::open(db_path(&p)).unwrap(); for (i, t) in [(5, a), (7, b)] { c.execute("UPDATE msgs SET m = ?1 WHERE sid = 's0' AND i = ?2", params![t, i]).unwrap(); } }
        let (mut s, mut v) = open(&p); assert!(aside(&d).is_none() && store::told().is_none()); assert_eq!((texts(&s, 0).len(), texts(&s, 1).len()), (10, 10));
        for i in [5, 7] { assert!(matches!(&*s.projects[0].sessions[0].convo.msgs.shared()[i], Msg::Newer(_))); }
        let there = |n: usize| { let r = rows(&p, "s0"); assert_eq!(r.len(), n); let v = |t: &str| serde_json::from_str::<serde_json::Value>(t).unwrap(); [a, b].iter().all(|t| r.iter().filter(|x| v(&x.1) == v(t)).count() == 1) };
        s.projects[0].sessions[0].convo.msgs.push(text("more".into())); v.save(s.clone()); assert_eq!(v.wrote.rows, 1); assert!(there(11));
        assert_eq!(rows(&p, "s0")[5].1, a, "not even written again");
        s.projects[0].sessions[0].convo.msgs.remove(6); v.save(s.clone()); assert!(there(10), "they moved");
        v.renew(); v.save(s.clone()); assert!(there(10), "a new file");
        // an older Tern's messages in its place: what the newer one wrote is kept before it goes
        drop(v); let mut o = store::load_file(&p, || None); o.projects[0].sessions[0].convo.msgs = vec![text("in 0.18.0".into())].into(); store::save_to(&p, &o);
        let _ = open(&p); assert!(older(&d)[0]["msgs"].as_array().unwrap().iter().any(|m| m["kind"] == "canvas"));
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (review) A chat the person closed is copied nowhere, also when Tern ends right then or cannot use the database,
    /// and closing one takes it out of the older-chats files.
    #[test]
    fn a_closed_chat_is_copied_nowhere() {
        let said = |d: &Path| files(d).into_iter().filter(|n| !n.ends_with("lock") && std::fs::read(d.join(n)).unwrap().windows(6).any(|w| w == b"secret")).collect::<Vec<_>>();
        for how in ["ended", "locked"] {
            let d = dir("closed"); let p = d.join("state.json"); let mut s = state(3, 0);
            store::save_to(&p, &s); for x in &mut s.projects[0].sessions { x.convo.msgs.push(text(if x.id == "s1" { "secret".into() } else { "hello".into() })); }
            { let (_, mut v) = open(&p); v.save(s.clone()); } assert!(!said(&d).is_empty());
            if how == "ended" { let (mut s, mut v) = open(&p); s.projects[0].sessions.remove(1); CUT.with(|c| c.set("named")); v.save(s); CUT.with(|c| c.set("")); }
            else {
                let c = Connection::open(db_path(&p)).unwrap(); c.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; INSERT INTO msgs VALUES('x', 0, '{}'); DELETE FROM msgs WHERE sid = 'x'; COMMIT;").unwrap();
                let (mut s, mut v) = open(&p); s.projects[0].sessions.remove(1); v.save(s);
            }
            assert_eq!(rows(&p, "s1").len(), 1, "{how}: still there");
            let (s, mut v) = open(&p); assert_eq!((texts(&s, 0), texts(&s, 1)), (vec!["hello".to_string()], vec!["hello".to_string()])); assert!(rows(&p, "s1").is_empty()); assert!(older(&d).is_empty(), "{how}: not copied");
            v.save(s); assert!(!std::fs::read_to_string(&p).unwrap().contains("closedChats"), "{how}: done"); drop(v);
            let _ = std::fs::remove_dir_all(&d);
        }
        // one the older-chats files have (an older Tern's visit), closed later; the others stay
        let d = dir("closed-later"); let p = d.join("state.json");
        store::save_to(&p, &state(3, 2)); let (s, mut v) = open(&p); v.save(s); drop(v);
        let mut old = store::load_file(&p, || None); for i in 0..2 { old.projects[0].sessions[i].convo.msgs.push(text("in 0.18.0".into())); } store::save_to(&p, &old);
        let (mut s, mut v) = open(&p); v.save(s.clone()); let ids = || older(&d).iter().map(|x| x["id"].as_str().unwrap().to_string()).collect::<Vec<_>>(); assert_eq!(ids(), ["s0", "s1"]);
        s.projects[0].sessions.remove(0); v.save(s.clone()); assert_eq!(ids(), ["s1"]);
        s.projects[0].sessions.remove(0); v.save(s.clone()); assert!(!files(&d).iter().any(|n| n.contains("older-chats")), "nothing left in it: gone");
        v.save(s.clone()); v.save(s); assert_eq!(v.wrote, Wrote::default());
        let _ = std::fs::remove_dir_all(&d);
    }
    /// A snapshot that waited in the background is not written over the one saved at quit.
    #[test]
    fn an_older_snapshot_never_replaces_a_newer_one() {
        let d = dir("order"); let p = d.join("state.json");
        store::save_to(&p, &state(1, 1)); let (mut s, mut v) = open(&p); let late = s.clone();
        s.projects[0].sessions[0].convo.msgs.push(text("the last words".into())); s.projects[0].name = "renamed".into();
        v.save_at(2, Some(s), vec![]); v.save_at(1, Some(late), vec![]); drop(v);
        let b = open(&p).0; assert_eq!((b.projects[0].name.as_str(), texts(&b, 0).len()), ("renamed", 2));
        let _ = std::fs::remove_dir_all(&d);
    }
    /// What was typed and not sent is there again after a crash, with its own chat; one letter more writes that one row and no
    /// state file; sent or cleared it is gone, in the same step as the message it became; so it is when the person closed its
    /// chat, but not while its chat waits for its project to open again. An older state, and one without a database, open as ever.
    #[test]
    fn what_was_not_sent_is_kept_with_its_chat() {
        let d = dir("drafts"); let p = d.join("state.json"); let has = |x: &Path| { let mut v: Vec<_> = open(x).1.drafts().into_iter().collect(); v.sort(); v };
        let put = |a: &str, b: &str| vec![(a.to_string(), b.to_string())]; let two = |a: &str, b: &str| vec![("s0".to_string(), a.to_string()), ("s1".to_string(), b.to_string())];
        store::save_to(&p, &state(3, 2)); let (mut s, mut v) = open(&p); assert!(v.drafts().is_empty(), "an older Tern's state");
        assert!(v.save_at(1, Some(s.clone()), two("hel", "other"))); assert_eq!((v.wrote.rows, v.wrote_drafts), (6, 2));
        assert!(v.save_at(2, None, put("s0", "hello"))); assert_eq!((v.wrote, v.wrote_drafts), (Wrote::default(), 1), "only that chat's text is written");
        assert!(v.save_at(3, None, put("s0", "hello"))); assert_eq!(v.wrote_drafts, 0);
        let c = crash(&d, "drafts-crash", false); assert_eq!(has(&c.join("state.json")), two("hello", "other"), "a crash right after");
        // an older one that comes late changes nothing
        v.save_at(2, None, put("s0", "hel")); drop(v); assert_eq!(has(&p), two("hello", "other"));
        // sent: the message is there and the text is gone, together
        let (_, mut v) = open(&p); s.projects[0].sessions[0].convo.msgs.push(text("hello".into())); v.save_at(1, Some(s.clone()), put("s0", ""));
        let c2 = crash(&d, "drafts-sent", false); let (b, w) = open(&c2.join("state.json")); assert_eq!(texts(&b, 0).last().unwrap(), "hello"); assert_eq!(w.drafts().into_iter().collect::<Vec<_>>(), put("s1", "other")); drop(w);
        // its project closed, another chat closed by the person
        v.save_at(2, None, put("s2", "closed by hand")); let gone = s.projects.remove(0); s.put_away("/x/shop", true, &gone.sessions[1]); v.save_at(3, Some(s.clone()), vec![]); drop(v);
        let (s, v) = open(&p); assert_eq!(v.drafts().into_iter().collect::<Vec<_>>(), put("s1", "other")); assert!(s.unsent[0].session.convo.msgs.is_empty() && rows(&p, "s1").is_empty(), "its messages are Claude's to bring back"); assert!(older(&d).is_empty()); drop(v);
        // 0.18.0 wrote the state meanwhile (it knows no such chat), or the state file was lost: kept with the older chats
        let mut old = s.clone(); old.unsent.clear(); store::save_to(&p, &old); assert!(has(&p).is_empty()); assert_eq!(older(&d)[0]["unsent"], "other");
        for x in [d, c, c2] { let _ = std::fs::remove_dir_all(&x); }
    }
    /// The database is locked for a whole run: what is typed then is there at the next start, and what was sent then does
    /// not come back (also when that run crashed, and when the one after it finds it locked too).
    #[test]
    fn a_locked_database_keeps_what_was_not_sent() {
        let d = dir("drafts-locked"); let p = d.join("state.json"); store::save_to(&p, &state(3, 1)); let (s, mut v) = open(&p);
        let put = |a: &str, b: &str| vec![(a.to_string(), b.to_string())]; let has = |v: &Saver| { let mut x: Vec<_> = v.drafts().into_iter().collect(); x.sort(); x };
        v.save_at(1, Some(s), [put("s0", "sent later"), put("s2", "left alone")].concat()); drop(v); let _ = store::told();
        let c = Connection::open(db_path(&p)).unwrap(); c.execute_batch("PRAGMA locking_mode=EXCLUSIVE; BEGIN EXCLUSIVE; INSERT INTO msgs VALUES('x', 0, '{}'); DELETE FROM msgs WHERE sid = 'x'; COMMIT;").unwrap();
        let (b, mut v) = open(&p); assert!(!v.save_at(1, None, [put("s0", "sent now"), put("s1", "typed meanwhile")].concat()), "everything is to be saved"); v.save_at(2, Some(b.clone()), vec![]); v.save_at(3, None, put("s0", "")); v.save_at(4, Some(b), vec![]); drop(v);
        let (b, mut v) = open(&p); assert_eq!(has(&v), put("s1", "typed meanwhile"), "locked again"); v.save_at(1, Some(b), vec![]); drop(v); drop(c); let _ = store::told();
        let all = [put("s1", "typed meanwhile"), put("s2", "left alone")].concat();
        let (b, mut v) = open(&p); assert_eq!(has(&v), all); v.save_at(1, Some(b), vec![]); drop(v);
        assert!(!std::fs::read_to_string(&p).unwrap().contains("typed meanwhile"), "in the database now"); assert_eq!(has(&open(&p).1), all);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// What the state file kept meanwhile goes from it with the next save of the boxes: a crash after that brought the older
    /// text back.
    #[test]
    fn an_older_text_leaves_the_state_file() {
        let d = dir("drafts-older"); let p = d.join("state.json"); store::save_to(&p, &state(1, 1)); let (mut s, v) = open(&p); drop(v);
        s.texts.insert("s0".into(), "older".into()); std::fs::write(&p, serde_json::to_string(&s).unwrap()).unwrap(); let put = |t: &str| vec![("s0".to_string(), t.to_string())];
        let (b, mut v) = open(&p); assert_eq!(v.drafts()["s0"], "older"); assert!(!v.save_at(1, None, put("newer")), "a full save is asked for"); assert!(v.save_at(2, Some(b), vec![]));
        assert!(!std::fs::read_to_string(&p).unwrap().contains("older")); assert!(v.save_at(3, None, put("newest")), "and once only"); drop(v);
        assert_eq!(open(&p).1.drafts()["s0"], "newest"); let _ = std::fs::remove_dir_all(&d);
    }
    /// A database damaged while Tern runs: what stands in the boxes goes into the new one too.
    #[test]
    fn a_damaged_database_keeps_what_was_not_sent() {
        let d = dir("drafts-hurt"); let p = d.join("state.json"); store::save_to(&p, &state(1, 1)); let (s, mut v) = open(&p); v.save_at(1, Some(s.clone()), vec![("s0".into(), "typed".into())]);
        v.renew(); v.save_at(2, Some(s), vec![]); drop(v); let _ = store::told(); let (b, v) = open(&p); assert_eq!((v.drafts()["s0"].as_str(), texts(&b, 0).len()), ("typed", 1));
        let _ = std::fs::remove_dir_all(&d);
    }
    /// The copy of the state before 0.18.1 goes 30 days after it was made, when the chats read well: it still has chats
    /// closed since. Other files kept aside stay, and it stays beside a database that does not open.
    #[test]
    fn the_copy_from_before_goes_after_30_days() {
        let d = dir("retire"); let p = d.join("state.json"); let f = before_path(&p); let day = |n: u64| std::time::Duration::from_secs(n * 86_400);
        store::save_to(&p, &state(1, 2)); let (s, mut v) = open(&p); v.save(s); drop(v); assert!(f.exists());
        let more = [d.join("state.older-chats-1.json"), d.join("state.unreadable-1.chats.db")]; for m in &more { std::fs::write(m, "[]").unwrap(); }
        let old = |days: u64| { for x in more.iter().chain([&f]) { std::fs::File::options().write(true).open(x).unwrap().set_modified(std::time::SystemTime::now() - day(days)).unwrap(); } };
        old(29); open(&p); assert!(f.exists());
        // a damaged database: not then
        old(31); let good = std::fs::read(db_path(&p)).unwrap(); std::fs::write(db_path(&p), vec![b'x'; 8192]).unwrap(); for e in ["-wal", "-shm"] { let mut f = db_path(&p).into_os_string(); f.push(e); let _ = std::fs::remove_file(f); }
        let (_, v) = open(&p); drop(v); let _ = store::told(); assert!(f.exists(), "the chats did not read");
        for e in ["-wal", "-shm"] { let mut f = db_path(&p).into_os_string(); f.push(e); let _ = std::fs::remove_file(f); } std::fs::write(db_path(&p), good).unwrap();
        // the start after that one reads well: the copy may still have what was damaged, so it stays beside the file kept aside
        let (s, v) = open(&p); assert_eq!(texts(&s, 0).len(), 2); drop(v); assert!(f.exists(), "a damaged file is there");
        for e in std::fs::read_dir(&d).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("state.unreadable-")) { std::fs::remove_file(e.path()).unwrap(); }
        // nor with a state that is not what its file says
        let mut none = Saved::default(); drop(Saver::open(&p, &mut none, false)); assert!(f.exists(), "the state was not read");
        drop(open(&p)); assert!(!f.exists()); assert!(more[0].exists());
        let _ = std::fs::remove_dir_all(&d);
    }
    /// Another Tern has the files: this one shows them and writes neither. And only this person can read them.
    #[test]
    fn one_tern_writes_and_only_its_person_reads() {
        use std::os::unix::{fs::PermissionsExt, io::AsRawFd};
        let d = dir("two"); let p = d.join("state.json");
        std::fs::write(&p, serde_json::to_string(&state(1, 3)).unwrap()).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::write(db_path(&p), b"").unwrap(); std::fs::set_permissions(db_path(&p), std::fs::Permissions::from_mode(0o644)).unwrap();
        let (s, mut v) = open(&p); assert_eq!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o777, 0o600); v.save(s);
        for n in files(&d) { assert_eq!(std::fs::metadata(d.join(&n)).unwrap().permissions().mode() & 0o777, 0o600, "{n}"); }
        assert!(files(&d).iter().any(|n| n.ends_with("-wal")) && files(&d).iter().any(|n| n.ends_with("-shm")), "{:?}", files(&d));
        // (a copy of the folder, its lock taken on another open file: another process to flock)
        let c = crash(&d, "two-b", false); let q = c.join("state.json"); let f = std::fs::File::open(c.join("state.lock")).unwrap(); assert_eq!(unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) }, 0);
        let (json, db) = (std::fs::read(&q).unwrap(), std::fs::read(db_path(&q)).unwrap()); let _ = store::told();
        let (mut b, mut v) = open(&q); assert_eq!(texts(&b, 0).len(), 3); assert!(store::told().unwrap().contains("another Tern"));
        b.projects[0].sessions.clear(); v.save(b); drop(v);
        assert_eq!((std::fs::read(&q).unwrap(), std::fs::read(db_path(&q)).unwrap()), (json, db));
        for d in [d, c] { let _ = std::fs::remove_dir_all(&d); }
    }
}
