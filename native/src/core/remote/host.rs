//! The Mac being worked on: lets guests in (trusted, password, or asked), then does what they ask: files, git, and
//! Claude sessions. A session keeps running when the guest goes away; its output is kept (numbered) and sent when the
//! guest comes back.
use super::auth::{self, HostCfg};
use super::proto::{read_any, read_msg, read_msg_max, write_msg, Got, Msg, Op, SessEv, MAX_MSG, MAX_PRE, VERSION};
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot};

/// What the host's window hears about.
#[derive(Clone, Debug, PartialEq)]
pub enum HostEv {
    /// a Mac asks to come in: answer with Host::answer(ask, allow)
    Ask { ask: u64, name: String, id: String },
    Joined { name: String, id: String },
    Left { name: String, id: String },
    WrongPassword { name: String, locked_min: Option<u64> },
    /// a guest asks this Tern to update itself (when Claude is done here)
    UpdateWanted { name: String },
    /// the question is over (answered, or nobody answered in time): its card goes away
    AskEnded { ask: u64, timed_out: bool },
    /// something a person should hear (a teammate session finished its task): the server's log, a window's notification
    Notice { title: String, text: String },
    /// a Tern Server: a device came in with the pairing code (it is trusted from now on)
    Paired { name: String, id: String },
    /// a Tern Server: a device was not let in, and why (for the server's log)
    Refused { name: String, id: String, why: String },
}

/// How long a question waits for an answer.
const ASK_WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 2 } else { 120 });
/// Output kept per session for a guest that is away (the oldest goes first): at most this many events and bytes.
const LOG_MAX: usize = 50_000;
const LOG_BYTES: usize = 16 * 1024 * 1024;
/// A program's output with no one to replay it to for long (a language server): a small tail only.
const LOG_BYTES_PROC: usize = 2 * 1024 * 1024;
/// Ended sessions and terminals are forgotten after this long.
const ENDED_KEEP: std::time::Duration = std::time::Duration::from_secs(24 * 3600);
/// A peer has this long to say who it is and prove its password (asking the user here is not counted).
const HELLO_WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 3 } else { 10 });
/// Peers not let in yet, at once (more are refused until those finish).
const KNOCKING_MAX: usize = 8;
static KNOCKING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// (0.11.0) When a terminal here last printed (an update waits while terminals work).
static TERM_OUT: AtomicU64 = AtomicU64::new(0);
/// (0.11.0) When this server restarts for an update (ms; 0 none): every device says it 5 minutes before.
pub static RESTART_AT: AtomicU64 = AtomicU64::new(0);
/// What a guest reads when it asked for something this Tern does not know.
pub fn unknown_text(kind: &str) -> String { format!("Tern on the other machine does not know \"{}\" (update both to the same version)", kind.chars().take(60).collect::<String>()) }
/// The settings as they are on disk now: kept, and any connected device no longer on the list is disconnected (it was
/// removed by `tern-server remove`, whoever read the list first).
pub(crate) fn apply_cfg(inner: &Inner, fresh: HostCfg) {
    *inner.cfg.lock().unwrap() = fresh.clone();
    // a device no longer let in: its key is forgotten too
    inner.keys.lock().unwrap().retain(|id, _| fresh.is_trusted(id));
    inner.key_names.lock().unwrap().retain(|id, _| fresh.is_trusted(id));
    if !fresh.server { return }
    for (_, (_, gid, conn)) in inner.guests.lock().unwrap().iter() { if !fresh.is_trusted(gid) { conn.close(1u32.into(), b"removed"); } }
}
/// What a device that is not paired reads, from a Tern Server.
pub const PAIR_HOW: &str = "This is a Tern Server: pair this device first. On the server run  tern-server pair  and enter the pairing string it shows in Tern (Connect to a server…).";
/// One write of a file at a time here, and no read in the middle of one: a save's check and its write are one step
/// (two guests saving with the same base), and a read never sees a file half written. A lock per file, so a slow file
/// holds up only itself.
static FILE_LOCKS: Mutex<Option<HashMap<String, Arc<Mutex<()>>>>> = Mutex::new(None);
pub fn file_lock(path: &str) -> Arc<Mutex<()>> {
    let mut g = FILE_LOCKS.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 4096 { m.retain(|_, l| Arc::strong_count(l) > 1); }
    m.entry(path.to_string()).or_default().clone()
}
/// Kept for the tests that compare it with a plain write: Tern writes a file in place.
#[cfg(test)] pub fn write_whole(path: &str, text: &str) -> Result<(), String> { crate::core::fsx::write_file(path, text) }
/// Whether a save based on `base` may replace what is at `path` now: refused when the file changed since, was removed,
/// or is no longer text.
pub fn may_write(path: &str, text: &str, base: Option<&str>) -> Result<(), String> {
    let Some(b) = base.filter(|b| b.starts_with("s1:")) else { return Ok(()) };
    match std::fs::read(path) {
        Err(_) => Err("conflict gone".into()),
        Ok(bytes) => match String::from_utf8(bytes) {
            Err(_) => Err("conflict not-text".into()),
            Ok(now) => { let h = super::proto::text_hash(&now); if h != b && h != super::proto::text_hash(text) { Err(format!("conflict {h}")) } else { Ok(()) } }
        },
    }
}
fn ev_size(ev: &SessEv) -> usize { match ev { SessEv::Line(l) | SessEv::Stderr(l) | SessEv::Bytes(l) => l.len() + 16, SessEv::Exited(_) => 16 } }
/// Keep an event for a guest that comes back, within the session's limits.
fn keep(s: &mut HostSess, seq: u64, ev: SessEv) {
    s.bytes += ev_size(&ev);
    if matches!(ev, SessEv::Exited(_)) { s.ended = Some(std::time::SystemTime::now()); }
    s.log.push_back((seq, ev));
    let cap = if s.small_log { LOG_BYTES_PROC } else { LOG_BYTES };
    while s.log.len() > LOG_MAX || (s.bytes > cap && s.log.len() > 1) { if let Some((_, e)) = s.log.pop_front() { s.bytes = s.bytes.saturating_sub(ev_size(&e)); } }
}
/// Send an event to every device showing the session (but `skip`: the device that wrote it), dropping those gone.
fn fan_out(s: &mut HostSess, sid: &str, seq: u64, ev: &SessEv, skip: Option<u64>) {
    s.sinks.retain(|(n, tx)| Some(*n) == skip || tx.send(Msg::Ev { sid: sid.to_string(), seq, ev: ev.clone() }).is_ok());
}
fn add_sink(s: &mut HostSess, no: u64, tx: &mpsc::UnboundedSender<Msg>) { s.sinks.retain(|(n, _)| *n != no); s.sinks.push((no, tx.clone())); }
/// The key of a session or terminal: Claude's sessions by their id alone (any trusted device may show them), a
/// device's terminals and programs by device (and sessions started by a Tern before 0.6.3, kept as they were).
fn skey(inner: &Inner, guest: &str, sid: &str) -> String {
    let m = inner.sess.lock().unwrap();
    // a terminal tab this machine opened itself: any device may show it
    if let Some(t) = sid.strip_prefix("pty:").filter(|t| t.starts_with("srv-")) { return format!("srv/{t}") }
    // a device's own terminals and programs ("<device>/…") are never reached by naming them
    if !sid.contains('/') && m.contains_key(sid) { sid.to_string() } else { format!("{guest}/{sid}") }
}

// ---------------------------------------------------------------- the machine's sessions (sessions.json)
/// A Claude session of this machine, kept across restarts: every trusted device lists them and joins.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct RegEntry {
    pub sid: String, pub cwd: String,
    #[serde(default)] pub title: String, #[serde(default)] pub mode: String, #[serde(default)] pub effort: String, #[serde(default)] pub model: String,
    /// Claude Code's own session id (its transcript, --resume)
    #[serde(default)] pub claude_id: String,
    #[serde(default)] pub rev: u64, #[serde(default)] pub last: u64, #[serde(default)] pub by: String,
    #[serde(default)] pub role: String,
    /// the project it belongs to (its root on this machine; a worktree session runs in another folder)
    #[serde(default)] pub project: String,
    /// the device that started it (its Claude account is used: its own key, or the company key)
    #[serde(default)] pub by_id: String,
    /// its own git worktree here (0.6.7): it works on its own branch, merged or opened as a pull request when done
    #[serde(default, skip_serializing_if = "Option::is_none")] pub wt: Option<crate::core::store::Worktree>,
    /// whose account it runs on, as said to people ("Ann's key", "the company key", "the server's login")
    #[serde(default)] pub account: String,
    /// (0.8.3) more arguments for its Claude (a run: only its automation's MCP servers, the sandbox)
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub extra: Vec<String>,
    /// (0.11.0) its person let others type in it ("Let others type")
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub shared: bool,
    /// (0.15.0) its account as one key (`usage::acct_key`): the plan windows a device asks for (`plan_limits`)
    #[serde(rename = "acctKey", default, skip_serializing_if = "String::is_empty")] pub acct_key: String,
}
const REG_MAX: usize = 500;
fn reg_path(dir: &std::path::Path) -> PathBuf { dir.join("sessions.json") }
pub fn reg_load(dir: &std::path::Path) -> Vec<RegEntry> {
    let Ok(t) = std::fs::read_to_string(reg_path(dir)) else { return vec![] };
    match serde_json::from_str(&t) { Ok(v) => v, Err(_) => { let _ = std::fs::rename(reg_path(dir), dir.join("sessions.json.bad")); vec![] } }
}
pub(crate) fn reg_edit(inner: &Inner, f: impl FnOnce(&mut Vec<RegEntry>)) {
    let _one = REG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut v = reg_load(&inner.dir);
    let before = v.clone();
    f(&mut v);
    if v == before { return }
    v.sort_by(|a, b| b.last.cmp(&a.last)); v.truncate(REG_MAX);
    if let Ok(t) = serde_json::to_string_pretty(&v) { let _ = super::auth::write_private(&reg_path(&inner.dir), &t); }
}
static REG_LOCK: Mutex<()> = Mutex::new(());
static START_LOCK: Mutex<()> = Mutex::new(());
/// A number for one start of a program, different across restarts of the machine (never 0).
fn new_epoch() -> u32 {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    static N: AtomicU64 = AtomicU64::new(0);
    let x = (t as u64) ^ ((std::process::id() as u64) << 32) ^ N.fetch_add(0x9E37_79B9_7F4A_7C15, Ordering::Relaxed);
    ((x ^ (x >> 32)) as u32).max(1)
}
/// The value after a flag in Claude's arguments ("" when it is not there).
fn arg_after(args: &[String], flag: &str) -> String { args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned().unwrap_or_default() }
fn reg_touch(inner: &Inner, sid: &str, f: impl FnOnce(&mut RegEntry)) {
    reg_edit(inner, |v| { if let Some(e) = v.iter_mut().find(|e| e.sid == sid) { f(e); } });
}
/// Whether a worktree's work is in its base now (git says: its branch is merged and nothing is left uncommitted);
/// None when git cannot tell (the folder is gone).
fn wt_merged(root: &str, w: &crate::core::store::Worktree) -> Option<bool> {
    let git = |dir: &str, a: &[&str]| std::process::Command::new("git").arg("-C").arg(dir).args(a).stdin(std::process::Stdio::null()).output().ok();
    if !std::path::Path::new(&w.path).is_dir() { return None }
    let clean = git(&w.path, &["--no-optional-locks", "status", "--porcelain"]).filter(|o| o.status.success()).map(|o| o.stdout.is_empty())?;
    let ahead = git(root, &["rev-list", "--count", &format!("{}..{}", w.base, w.branch)]).filter(|o| o.status.success()).and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok())?;
    Some(clean && ahead == 0 && w.merged)
}
/// The sessions of a project (in its folder, its subfolders, or its worktrees), newest first, with what each is doing
/// now.
fn sessions_of(inner: &Inner, root: &str, guest: &str) -> serde_json::Value {
    let root = root.trim_end_matches('/');
    let under = |c: &str| !root.is_empty() && (c == root || c.starts_with(&format!("{root}/")));
    let mut reg: Vec<RegEntry> = reg_load(&inner.dir).into_iter().filter(|e| under(&e.cwd) || (!e.project.is_empty() && e.project.trim_end_matches('/') == root)).collect();
    // a worktree's "merged" as git has it now (work after a merge makes it unmerged again, for every device)
    for e in reg.iter_mut() { let p = if e.project.is_empty() { root.to_string() } else { e.project.clone() }; if let Some(w) = e.wt.as_mut() { if let Some(m) = wt_merged(&p, w) { w.merged = m; } } }
    let m = inner.sess.lock().unwrap();
    serde_json::Value::Array(reg.into_iter().map(|e| {
        let s = m.get(&e.sid).filter(|s| !s.done);
        let mut j = serde_json::to_value(&e).unwrap_or_default();
        if let Some(s) = s { j["rev"] = s.rev.max(e.rev).into(); }
        j["running"] = s.is_some().into();
        j["busy"] = s.is_some_and(|s| s.busy).into();
        j["waiting"] = s.is_some_and(|s| !s.waiting.is_empty()).into();
        j["devices"] = s.map(|s| s.sinks.len()).unwrap_or(0).into();
        // (0.11.0) whose it is, and whether this device may type in it (else it watches)
        j["person"] = { let p = person_of(inner, &e.by_id); if p.is_empty() { e.by.clone() } else { p } }.into();
        j["mine"] = (e.by_id.is_empty() || inner.cfg.lock().unwrap().same_person(guest, &e.by_id)).into();
        j["can_type"] = may_drive_sess(inner, guest, &e.sid).is_ok().into();
        j["shared"] = e.shared.into();
        if j["mine"] == true { let a = join_asks(&e.sid); if !a.is_empty() { j["asks"] = a.into(); } }
        j
    }).collect())
}

/// End a terminal and everything it started: the job in front (its process group), the shell, and after a moment
/// whatever is left. Returns at once; the tab shows it ended when its program has.
fn end_terminal(s: &mut HostSess) {
    let pg = s.pty.as_ref().and_then(|p| p.process_group_leader()).filter(|g| *g > 0);
    let pid = s.pid as i32;
    unsafe {
        if let Some(g) = pg { libc::kill(-g, libc::SIGTERM); libc::kill(-g, libc::SIGHUP); }
        if pid > 0 { libc::kill(pid, libc::SIGHUP); libc::kill(pid, libc::SIGTERM); }
    }
    s.stdin = None; s.pty = None;
    std::thread::spawn(move || { std::thread::sleep(std::time::Duration::from_secs(3)); unsafe { if let Some(g) = pg { libc::kill(-g, libc::SIGKILL); } if pid > 0 { libc::kill(-pid, libc::SIGKILL); libc::kill(pid, libc::SIGKILL); } } });
}
/// Forget sessions and terminals that ended long ago.
fn forget_ended(inner: &Inner) {
    let mut m = inner.sess.lock().unwrap();
    m.retain(|_, s| !s.done || s.ended.is_none_or(|t| t.elapsed().is_ok_and(|e| e < ENDED_KEEP)));
    // a tab of the machine goes with its output
    inner.tabs.lock().unwrap().retain(|t| m.contains_key(&srv_key(&t.tid)));
}
/// This Tern's own program, for Claude's Tern tools started here (a guest names the Mac app's usual place).
/// This program's path (a run's MCP servers are started through it, with their secrets).
pub fn own_exe_pub() -> String { own_exe() }
fn own_exe() -> String { std::env::var("TERN_DB_MCP_BIN").unwrap_or_else(|_| std::env::current_exe().map(|p| p.to_string_lossy().to_string()).unwrap_or_default()) }
pub const MAC_APP_EXE: &str = "/Applications/Tern.app/Contents/MacOS/Tern";
/// The guest's arguments with Tern's program as it is on this machine (Linux, a Mac with Tern elsewhere, a test).
fn with_own_exe(args: &[String]) -> Vec<String> { with_exe(args, &own_exe()) }
fn with_exe(args: &[String], me: &str) -> Vec<String> {
    if me.is_empty() || me == MAC_APP_EXE { return args.to_vec() }
    let quoted = serde_json::to_string(me).unwrap_or_default(); let quoted = quoted.trim_matches('"');
    args.iter().map(|a| a.replace(MAC_APP_EXE, quoted)).collect()
}

/// Input for a program, written by a thread of its own: a program that is busy and not reading (a language server
/// indexing) must never hold up anything else here (it used to block the lock every session and terminal needs).
fn input(mut w: Box<dyn Write + Send>) -> Input {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>(); let left = Arc::new(std::sync::atomic::AtomicUsize::new(0)); let l = left.clone();
    std::thread::spawn(move || { while let Ok(b) = rx.recv() { if w.write_all(&b).and_then(|_| w.flush()).is_err() { break } l.fetch_sub(b.len(), Ordering::Relaxed); } drop(rx); l.store(0, Ordering::Relaxed); });
    Input { tx, left }
}
#[derive(Clone)]
struct Input { tx: std::sync::mpsc::Sender<Vec<u8>>, /** bytes the program has not taken yet */ left: Arc<std::sync::atomic::AtomicUsize> }
impl Input { fn send(&self, b: Vec<u8>) -> Result<(), std::sync::mpsc::SendError<Vec<u8>>> { let n = b.len(); self.left.fetch_add(n, Ordering::Relaxed); self.tx.send(b).inspect_err(|_| { self.left.fetch_sub(n, Ordering::Relaxed); }) } }
/// (0.18.1) A language server that does not read: the device that writes to it is answered later while this much waits here, so
/// what it types waits there, where a server that hangs is noticed (`lsp::Queue`).
const INPUT_WAITS: usize = 4 << 20;
struct HostSess { /** its folder (Claude's, a terminal's) */ cwd: String, /** a guest's Claude is in a turn (a message sent, no result yet) */ busy: bool, pid: u32, stdin: Option<Input>, pty: Option<Box<dyn portable_pty::MasterPty + Send>>, log: VecDeque<(u64, SessEv)>, next: u64, /** every device showing it (a session belongs to the machine, not to the device that started it) */ sinks: Vec<(u64, mpsc::UnboundedSender<Msg>)>, done: bool, /** Claude's whole messages so far ([`super::proto::turn_line`]) */ rev: u64, /** the seq of the last whole message: a device that joins gets what came after it */ mark: u64, /** questions Claude waits on (request id, seq) */ waiting: Vec<(String, u64)>, /** the device that wrote into it last: Tern's tool questions go to it */ last_writer: Option<u64>, /** this start of its program (random: process ids repeat after a restart of the machine) */ epoch: u32, /** a Claude session: its conversation, read from its output (the same reader as the window's) */ convo: Option<Box<crate::core::session::Convo>>, /** files its current turn changed */ touched: Vec<String>, /** bytes kept in `log` */ bytes: usize, /** keep only a small tail (language servers) */ small_log: bool, ended: Option<std::time::SystemTime>, /** (0.15.0) the account its Claude runs with (`usage::acct_key`): its plan windows are kept under it */ acct: String }

/// A device's name as the machine knows it (who set a variable, who asked), else the start of its ID.
pub fn guest_name(inner: &Inner, guest: &str) -> String { inner.cfg.lock().unwrap().trusted.iter().find(|t| t.id == guest).map(|t| t.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| guest.chars().take(10).collect()) }
pub struct Inner {
    dir: PathBuf,
    cfg: Mutex<HostCfg>,
    ui: Box<dyn Fn(HostEv) + Send + Sync>,
    asks: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    next: AtomicU64,
    sess: Mutex<HashMap<String, HostSess>>,
    /// terminal tabs this machine opened itself (Claude's tern_run while no window showed the session)
    tabs: Mutex<Vec<SrvTab>>,
    /// each device's own Claude API key, as its Tern sent it (in memory only: sent again after a restart)
    keys: Mutex<HashMap<String, String>>,
    /// (0.7.5) the name each device gave its key ("Work client"): said with the session's account
    key_names: Mutex<HashMap<String, String>>,
    /// (0.10.0) each device's own Claude account for its projects here: device → project root → choice
    proj_accts: Mutex<HashMap<String, HashMap<String, ProjAcct>>>,
    claude: String,
    name: String,
    me: String,
    /// connection number → (guest name, guest ID, closer)
    guests: Mutex<HashMap<u64, (String, String, iroh::endpoint::Connection)>>,
    /// what each connected guest's Tern can do (its Hello's caps; empty from older Terns), by connection number
    peer_caps: Mutex<HashMap<u64, Vec<String>>>,
}

#[derive(Clone)]
pub struct Host { pub inner: Arc<Inner>, ep: iroh::Endpoint }

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

impl Host {
    /// Serve on this endpoint (its ALPN list must include ALPN while access is on).
    pub fn start(ep: iroh::Endpoint, dir: PathBuf, claude: String, name: String, ui: impl Fn(HostEv) + Send + Sync + 'static) -> Host {
        let cfg = HostCfg::load_in(&dir);
        let inner = Arc::new(Inner { dir, cfg: Mutex::new(cfg), ui: Box::new(ui), asks: Default::default(), next: AtomicU64::new(1), sess: Default::default(), tabs: Default::default(), keys: Default::default(), key_names: Default::default(), proj_accts: Default::default(), claude, name, me: ep.id().to_string(), guests: Default::default(), peer_caps: Default::default() });
        load_kept_keys(&inner); load_proj_accts(&inner);
        // (0.8.1) before anything is served: the connectors' secrets of before become variables, and the connectors
        // of before stay approved as they are (one saved a moment later is not approved with them)
        super::vars::migrate(&super::serverauto2::agents_dir(&inner)); super::serverauto2::approve_old(&inner);
        let h = Host { inner, ep };
        // the team's work a stop cut off (any host: the tasks of the sessions it runs)
        h.reconcile_team();
        // every 20 s: the disk watch and the people's upkeep; a panic in one round never stops the next
        { let w = Arc::downgrade(&h.inner); std::thread::spawn(move || loop { std::thread::sleep(std::time::Duration::from_secs(if cfg!(test) { 2 } else { 20 })); let Some(i) = w.upgrade() else { break }; let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| watch_disk(&i))); let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| super::serverpeople::tick(&i))); }); }
        let h2 = h.clone();
        super::rt().spawn(async move {
            while let Some(inc) = h2.ep.accept().await {
                if !h2.inner.cfg.lock().unwrap().enabled { inc.refuse(); continue }
                let inner = h2.inner.clone();
                tokio::spawn(async move { if let Ok(conn) = inc.await { serve(inner, conn).await; } });
            }
        });
        h
    }
    #[allow(dead_code)] pub fn cfg(&self) -> HostCfg { self.inner.cfg.lock().unwrap().clone() }
    /// Read host.json again (changed by `tern-server remove` from another process): a device no longer trusted is
    /// disconnected at once.
    pub fn inner_arc(&self) -> Arc<Inner> { self.inner.clone() }
    /// Whether a device shows the session now (None: no such session).
    pub fn watched(&self, sid: &str) -> Option<bool> { self.inner.sess.lock().unwrap().get(sid).map(|s| !s.sinks.is_empty()) }
    pub fn reload(&self) { apply_cfg(&self.inner, HostCfg::load_in(&self.inner.dir)); }
    /// Who is connected and since when, for `tern-server status`: (name, ID).
    pub fn connected(&self) -> Vec<(String, String)> { self.guests() }
    pub fn update(&self, f: impl FnOnce(&mut HostCfg)) { let fresh = HostCfg::edit_in(&self.inner.dir, f); apply_cfg(&self.inner, fresh); }
    /// Answer a Mac that asked to come in.
    pub fn answer(&self, ask: u64, allow: bool) { if let Some(tx) = self.inner.asks.lock().unwrap().remove(&ask) { let _ = tx.send(allow); } }
    /// Who is connected now, in the order they came: (name, ID).
    pub fn guests(&self) -> Vec<(String, String)> { let g = self.inner.guests.lock().unwrap(); let mut v: Vec<_> = g.iter().collect(); v.sort_by_key(|x| *x.0); v.into_iter().map(|(_, (n, i, _))| (n.clone(), i.clone())).collect() }
    /// Remove a trusted Mac and disconnect it now.
    pub fn remove(&self, id: &str) {
        self.update(|c| c.trusted.retain(|t| t.id != id));
        for (_, (_, gid, conn)) in self.inner.guests.lock().unwrap().iter() { if gid == id { conn.close(1u32.into(), b"removed"); } }
    }
    /// A guest's Claude is in a turn here (an update waits for it).
    /// (0.11.0) A terminal printed in the last 2 minutes (a build, a dev server's output): an update waits for it.
    pub fn terminals_busy(&self) -> bool { now_ms().saturating_sub(TERM_OUT.load(Ordering::Relaxed)) < 120_000 }
    pub fn busy(&self) -> bool { self.inner.sess.lock().unwrap().iter().any(|(k, s)| !s.done && (s.busy || k.starts_with("srv/"))) || super::serverteam::busy(&self.inner) || super::serverruns::busy(&self.inner) }
    /// When the server starts: the team's unfinished work (see serverteam::reconcile).
    pub fn reconcile_team(&self) { let i = self.inner.clone(); let before = super::serverteam::working_at_start(&i); std::thread::spawn(move || super::serverteam::reconcile(&i, &before)); }
    /// Disconnect everyone (access turned off, or a new ID).
    pub fn disconnect_all(&self) { for (_, (_, _, conn)) in self.inner.guests.lock().unwrap().iter() { conn.close(2u32.into(), b"off"); } }
}

/// What a request is answered with. (0.18.2) A tool that is missing here is offered by a Tern that asks before it installs
/// (`installs::wanted`); an older one there has no such question, and no such place in its Settings.
fn answer(inner: &Inner, no: u64, id: u64, r: Result<serde_json::Value, String>) -> Msg {
    let e = match r { Ok(v) => return Msg::Resp { id, ok: Some(v), err: None }, Err(e) => e };
    let asks = || inner.peer_caps.lock().unwrap().get(&no).is_some_and(|c| c.iter().any(|c| c == "asks_installs"));
    let e = match crate::core::installs::wanted(&e) { Some(p) if !asks() => format!("{} is not installed on this machine. Update Tern on this device to install it", p.label), _ => e };
    Msg::Resp { id, ok: None, err: Some(e) }
}
async fn serve(inner: Arc<Inner>, conn: iroh::endpoint::Connection) {
    let guest = conn.remote_id().to_string();
    // a peer that opens no stream (or says nothing) is closed after the hello time
    let Ok(Ok((mut send, mut recv))) = tokio::time::timeout(HELLO_WAIT, conn.accept_bi()).await else { conn.close(3u32.into(), b"no hello"); return };
    let (name, caps) = match let_in(&inner, &guest, &mut send, &mut recv).await { Some(n) => n, None => { let _ = send.finish(); let _ = tokio::time::timeout(std::time::Duration::from_secs(5), conn.closed()).await; conn.close(4u32.into(), b"not let in"); return } };
    let no = inner.next.fetch_add(1, Ordering::Relaxed);
    inner.guests.lock().unwrap().insert(no, (name.clone(), guest.clone(), conn.clone()));
    inner.peer_caps.lock().unwrap().insert(no, caps);
    (inner.ui)(HostEv::Joined { name: name.clone(), id: guest.clone() });
    { let (i, g) = (inner.clone(), guest.clone()); std::thread::spawn(move || super::serverpeople::log(&i, &g, "connected", "")); }
    // extra streams: pages loaded through this Mac (only for a Mac that was let in, like everything else here)
    let c2 = conn.clone();
    let (i2, g2) = (inner.clone(), guest.clone());
    let tunnels = tokio::spawn(async move { while let Ok((s, r)) = c2.accept_bi().await {
        // (0.9.6) any address for an owner (or members the owner let use the network); else this machine's localhost only
        let any = is_owner(&i2, &g2) || i2.cfg.lock().unwrap().net_members;
        // (0.11.0) a viewer has no network through the server
        if is_viewer(&i2, &g2) { continue }
        tokio::spawn(tunnel_in(s, r, any, i2.clone(), g2.clone())); } });
    // one writer: replies and session output go out in order
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    let writer = tokio::spawn(async move { while let Some(m) = rx.recv().await {
        match write_msg(&mut send, &m).await {
            Ok(()) => {}
            // too large to send (a huge transcript): that request fails, the connection stays
            Err(e) if e.to_string() == "message too large" => { if let Msg::Resp { id, .. } = &m { if write_msg(&mut send, &Msg::Resp { id: *id, ok: None, err: Some("The answer is too large to send".into()) }).await.is_err() { break } } }
            Err(_) => break,
        }
    } });
    while let Ok(got) = read_any(&mut recv, MAX_MSG).await {
        // a request from a newer Tern: answered, and the link stays up
        let m = match got { Got::Msg(m) => m, Got::Unknown { kind, id } => { if let Some(id) = id { let _ = tx.send(Msg::Resp { id, ok: None, err: Some(unknown_text(&kind)) }); } continue } };
        let Msg::Req { id, op } = m else { continue };
        // a session's start, stop, messages and attach are done in the order they came (a stop and the start that
        // follows it must not swap); they are quick. Everything else runs on its own.
        if matches!(op, Op::Start { .. } | Op::Stop { .. } | Op::Send { .. } | Op::Attach { .. }) {
            let _ = tx.send(answer(&inner, no, id, handle(&inner, &guest, no, &tx, op).await));
            continue
        }
        let (inner, tx, guest) = (inner.clone(), tx.clone(), guest.clone());
        tokio::spawn(async move {
            let _ = tx.send(answer(&inner, no, id, handle(&inner, &guest, no, &tx, op).await));
        });
    }
    // gone: its sessions keep running, their output is kept for when it comes back
    for s in inner.sess.lock().unwrap().values_mut() { s.sinks.retain(|(n, _)| *n != no); }
    inner.guests.lock().unwrap().remove(&no);
    { let (i, g) = (inner.clone(), guest.clone()); std::thread::spawn(move || super::serverpeople::log(&i, &g, "disconnected", "")); }
    inner.peer_caps.lock().unwrap().remove(&no);
    writer.abort(); tunnels.abort();
    (inner.ui)(HostEv::Left { name, id: guest });
}

/// The door: trusted Macs come in, a right password comes in (and is trusted from then on), anyone else is asked about.
async fn let_in(inner: &Arc<Inner>, guest: &str, send: &mut iroh::endpoint::SendStream, recv: &mut iroh::endpoint::RecvStream) -> Option<(String, Vec<String>)> {
    // a peer that is not trusted yet: a few at once, a short time, small messages
    // the list on disk decides (a device removed a moment ago by another process is not trusted any more)
    let trusted = if inner.cfg.lock().unwrap().server { HostCfg::load_in(&inner.dir).is_trusted(guest) } else { inner.cfg.lock().unwrap().is_trusted(guest) };
    struct Knock(bool);
    impl Drop for Knock { fn drop(&mut self) { if self.0 { KNOCKING.fetch_sub(1, Ordering::Relaxed); } } }
    let _k = if trusted { Knock(false) } else {
        if KNOCKING.fetch_add(1, Ordering::Relaxed) >= KNOCKING_MAX { KNOCKING.fetch_sub(1, Ordering::Relaxed); let _ = write_msg(send, &Msg::Denied { why: "Busy with other connections. Try again in a moment.".into() }).await; return None }
        Knock(true)
    };
    let Ok(Ok(Msg::Hello { name, version, caps, .. })) = tokio::time::timeout(HELLO_WAIT, read_msg_max(recv, MAX_PRE)).await else { return None };
    // as a device calls itself, without anything that could forge a line in a log
    let name: String = name.chars().filter(|c| !c.is_control()).take(80).collect();
    if version != VERSION { let _ = write_msg(send, &Msg::Denied { why: format!("The other machine has a different Tern (protocol {version}, here {VERSION}). Update both to the same version.") }).await; return None }
    let welcome = |home: String| Msg::Welcome { home, name: inner.name.clone(), version: crate::core::update::current().to_string(),
        // (0.18.0) a viewer's device leaves out what this machine would refuse it (its files as a download, its pages)
        caps: { let mut c = super::proto::caps(); if is_viewer(inner, guest) { c.push(super::ONLY_WATCHES.into()); } c } };
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    if inner.cfg.lock().unwrap().is_trusted(guest) {
        // seen again (not let in again if it was removed meanwhile)
        let mut still = false;
        let fresh = HostCfg::edit_in(&inner.dir, |c| { if c.is_trusted(guest) { c.trust(guest, &name, now_ms()); still = true; } });
        apply_cfg(inner, fresh);
        if !still { let _ = write_msg(send, &Msg::Denied { why: PAIR_HOW.into() }).await; return None }
        write_msg(send, &welcome(home)).await.ok()?; return Some((name, caps))
    }
    // (0.11.0) suspended, or its access ended: said plainly (a pairing code does not let it in again)
    if inner.cfg.lock().unwrap().server && HostCfg::load_in(&inner.dir).is_known(guest) { let _ = write_msg(send, &Msg::Denied { why: "Your access to this server is paused or has ended. Ask its owner.".into() }).await; return None }
    let nonce = auth::random_hex(16);
    // a Tern Server: a pairing code or nothing (no one is there to ask; a password is not used)
    if inner.cfg.lock().unwrap().server {
        let Some(pc) = auth::take_pair_code(&inner.dir, now_ms()) else { let _ = write_msg(send, &Msg::Denied { why: PAIR_HOW.into() }).await; (inner.ui)(HostEv::Refused { name: name.clone(), id: guest.to_string(), why: "no pairing code on the server".into() }); return None };
        if write_msg(send, &Msg::Challenge { host: inner.name.clone(), nonce: nonce.clone(), salt: Some(pc.salt.clone()), version: VERSION }).await.is_err() { auth::give_back_pair_code(&inner.dir, pc, false); return None }
        let Ok(Ok(Msg::Hello { proof, .. })) = tokio::time::timeout(HELLO_WAIT, read_msg_max(recv, MAX_PRE)).await else { auth::give_back_pair_code(&inner.dir, pc, false); return None };
        let hash = hex::decode(&pc.hash).ok().and_then(|b| <[u8; 32]>::try_from(b.as_slice()).ok());
        if let (Some(proof), Some(hash)) = (proof, hash) {
            if auth::check(&hash, &nonce, guest, &inner.me, &proof) {
                { let fresh = HostCfg::edit_in(&inner.dir, |c| c.trust_as(guest, &name, now_ms(), &pc.person)); apply_cfg(inner, fresh); }
                super::serverpeople::log(inner, guest, "paired", &name);
                (inner.ui)(HostEv::Paired { name: name.clone(), id: guest.to_string() });
                write_msg(send, &welcome(home)).await.ok()?; return Some((name, caps))
            }
            auth::give_back_pair_code(&inner.dir, pc, true);
            (inner.ui)(HostEv::Refused { name: name.clone(), id: guest.to_string(), why: "wrong pairing code".into() });
            let _ = write_msg(send, &Msg::Denied { why: "Wrong pairing code (or it has ended). On the server, run  tern-server pair  for a new one.".into() }).await;
            return None
        }
        // no answer with a code: the code stays for the device it is meant for
        auth::give_back_pair_code(&inner.dir, pc, false);
        let _ = write_msg(send, &Msg::Denied { why: PAIR_HOW.into() }).await;
        return None
    }
    let pw = inner.cfg.lock().unwrap().pw_hash();
    write_msg(send, &Msg::Challenge { host: inner.name.clone(), nonce: nonce.clone(), salt: pw.as_ref().map(|p| p.0.clone()), version: VERSION }).await.ok()?;
    let Ok(Ok(Msg::Hello { proof, .. })) = tokio::time::timeout(HELLO_WAIT, read_msg_max(recv, MAX_PRE)).await else { return None };
    if let (Some(proof), Some((_, hash))) = (proof, pw) {
        let now = now_ms();
        let locked = inner.cfg.lock().unwrap().guard.locked(now);
        if let Some(ms) = locked { let _ = write_msg(send, &Msg::Denied { why: format!("Too many wrong passwords: the password works again in {} min. You can connect without it and be let in there.", ms.div_ceil(60_000)) }).await; return None }
        if auth::check(&hash, &nonce, guest, &inner.me, &proof) {
            { let fresh = HostCfg::edit_in(&inner.dir, |c| { c.guard.ok(); c.trust(guest, &name, now); }); apply_cfg(inner, fresh); }
            write_msg(send, &welcome(home)).await.ok()?; return Some((name, caps))
        }
        let lock = { let mut l = None; let fresh = HostCfg::edit_in(&inner.dir, |c| { l = c.guard.fail(now); }); apply_cfg(inner, fresh); l };
        (inner.ui)(HostEv::WrongPassword { name: name.clone(), locked_min: lock.map(|ms| ms / 60_000) });
        let _ = write_msg(send, &Msg::Denied { why: match lock { Some(ms) => format!("Wrong password. Too many tries: the password works again in {} min.", ms / 60_000), None => "Wrong password.".into() } }).await;
        return None
    }
    // no password given: ask (one question at a time, so nobody can flood the screen)
    if !inner.asks.lock().unwrap().is_empty() { let _ = write_msg(send, &Msg::Denied { why: "The other machine is answering another request. Try again in a moment.".into() }).await; return None }
    let ask = inner.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    inner.asks.lock().unwrap().insert(ask, tx);
    write_msg(send, &Msg::Waiting).await.ok()?;
    (inner.ui)(HostEv::Ask { ask, name: name.clone(), id: guest.to_string() });
    let answer = tokio::time::timeout(ASK_WAIT, rx).await;
    let timed_out = answer.is_err();
    let allowed = answer.ok().and_then(|r| r.ok()).unwrap_or(false);
    inner.asks.lock().unwrap().remove(&ask);
    (inner.ui)(HostEv::AskEnded { ask, timed_out });
    if allowed {
        { let fresh = HostCfg::edit_in(&inner.dir, |c| c.trust(guest, &name, now_ms())); apply_cfg(inner, fresh); }
        write_msg(send, &welcome(home)).await.ok()?; Some((name, caps))
    } else { let _ = write_msg(send, &Msg::Denied { why: if timed_out { "Nobody clicked Allow there within 2 minutes. Try again, or connect with its password.".into() } else { "Not allowed there.".into() } }).await; None }
}

fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> impl std::future::Future<Output = Result<T, String>> {
    async move { tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())? }
}

#[cfg(test)] pub static TEST_PTY_IN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
#[cfg(test)] pub static TEST_PTY_DELAY_MS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
async fn handle(inner: &Arc<Inner>, guest: &str, no: u64, tx: &mpsc::UnboundedSender<Msg>, op: Op) -> Result<serde_json::Value, String> {
    use crate::core::fsx;
    use serde_json::json;
    // (0.11.0) a viewer reads and watches only
    if is_viewer(inner, guest) && !viewer_may(&op) { return Err(VIEWER_NO.into()) }
    Ok(match op {
        Op::Ping => json!("pong"),
        Op::ListDir { path } => { let v = blocking(move || fsx::list_dir(std::path::Path::new(&path))).await?; json!(v.into_iter().map(|e| json!([e.name, e.path, e.is_dir])).collect::<Vec<_>>()) }
        Op::Read { path } => json!(blocking(move || { let l = file_lock(&path); let _r = l.lock().unwrap_or_else(|e| e.into_inner()); fsx::read_file(std::path::Path::new(&path)) }).await?),
        Op::Write { path, text, base } => { blocking(move || {
            // changed, removed or no longer text here since the writer last saw it (Claude, a terminal, someone else):
            // not overwritten; checked and written as one step
            // written in place, as before 0.6.0 (links, permissions, Finder tags and the file's identity stay)
            let l = file_lock(&path); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
            may_write(&path, &text, base.as_deref())?;
            fsx::write_file(&path, &text)?;
            // (0.9.1) Local History keeps the saved version here (the device sends nothing more)
            crate::core::localhistory::snapshot_later(&path, Some(text), "Saved", "");
            Ok(())
        }).await?; json!(true) }
        Op::GitStatus { root, limit } => json!(blocking(move || Ok(crate::core::gitstat::status_list(&root, limit.unwrap_or_else(crate::core::gitstat::limit)))).await?),
        Op::GitBranch { root } => json!(blocking(move || Ok(fsx::git_branch(&root))).await?),
        Op::GitShowHead { root, path } => json!(blocking(move || Ok(fsx::git_show_head(&root, &path))).await?),
        Op::Patch { root, a, b } => json!(blocking(move || match a { Some(a) => crate::core::review::patch_for(&root, Some(&crate::core::review::ReviewReq { title: String::new(), cwd: root.clone(), a, b, files: vec![], wt_sid: None })), None => crate::core::review::patch_for(&root, None) }).await?),
        Op::Review { root, act, file, a, b, modified } => json!(blocking(move || if act == "revert" { crate::core::review::revert_lines(&root, &file, a, b, modified).map(|n| format!("Reverted {n} change{}", if n == 1 { "" } else { "s" })) } else { crate::core::review::file_act(&root, &file, &act) }).await?),
        Op::Start { sid, args, cwd, model, opts } => {
            // typed (0.7.0): this machine builds Claude's arguments from what the session wants, and keeps that
            let mut opts = opts;
            if let Some(o) = opts.as_mut() {
                // (0.17.0) no mode chosen: this machine's Claude Code settings say it (a run's session: always Manual;
                // skipping permissions by default is the owner's own choice, never given to another person)
                if o.mode.is_empty() && !matches!(o.role.as_str(), "run" | "review" | "automation") { o.mode = crate::core::claude_update::start_mode(); if o.mode == "bypassPermissions" && !is_owner(inner, guest) { o.mode = "manual".into(); } }
                o.mode = match o.mode.as_str() { "" | "default" | "manual" => "manual".into(), m @ ("acceptEdits" | "plan" | "auto" | "bypassPermissions" | "dontAsk") => m.to_string(), m => return Err(format!("Not a permission mode: {m} (manual, acceptEdits, plan, auto, bypassPermissions)")) };
            }
            // (0.8.x) a run's or a reviewer's session, whoever starts it: never skips permissions, none of Tern's own tools,
            // and its mode stays the machine's (a device cannot turn it to bypass for the machine's next start either)
            let known = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid);
            // (0.11.0) another person's session that is not running: not started again on your account (fork it);
            // a running one is joined (watched)
            let running_now = inner.sess.lock().unwrap().get(&sid).is_some_and(|s| !s.done);
            if known.is_some() && !running_now { may_drive_sess(inner, guest, &sid)?; }
            if !running_now && !is_owner(inner, guest) && !sid.contains('~') {
                let team = inner.cfg.lock().unwrap().team.clone();
                if !team.members_skip && opts.as_ref().is_some_and(|o| o.mode == "bypassPermissions") { return Err("The server's owner turned off \"skip permissions\" for members: choose another mode".into()) }
                if team.max_sessions > 0 {
                    let me = person_of(inner, guest);
                    let reg = reg_load(&inner.dir);
                    let mine = { let m = inner.sess.lock().unwrap(); reg.iter().filter(|e| m.get(&e.sid).is_some_and(|s| !s.done) && person_of(inner, &e.by_id) == me).count() as u32 };
                    if mine >= team.max_sessions { return Err(format!("limit:You have {mine} sessions running (the owner's limit is {}): stop one first", team.max_sessions)) }
                }
            }
            let run_role = |r: &str| r == "run" || r == "review";
            if known.as_ref().is_some_and(|e| run_role(&e.role)) || opts.as_ref().is_some_and(|o| run_role(&o.role)) {
                let Some(o) = opts.as_mut() else { return Err("A run's session starts the machine's way".into()) };
                o.db_tools = false;
                if o.mode == "bypassPermissions" { o.mode = known.as_ref().map(|e| e.mode.clone()).filter(|m| !m.is_empty() && m != "bypassPermissions").unwrap_or_else(|| "manual".into()); }
            }
            let typed = opts.is_some();
            let model = match &opts { Some(o) => o.model.clone(), _ => model };
            let args = match &opts { Some(o) => { let mut a = crate::core::engine::spec_args(o, &sid, &own_exe()); if !o.db_tools && (known.as_ref().is_some_and(|e| run_role(&e.role)) || run_role(&o.role)) { a.retain(|x| x != "--allow-dangerously-skip-permissions"); } a } None => args };
            // the browser on the server (0.7.1), when this machine has it on
            let args = if crate::core::browser::enabled() && crate::core::browser::installed() && !sid.contains('~') { crate::core::browser::with_browser(args) } else { args };
            // one start at a time (two devices writing into a stopped session start one Claude)
            let _one = START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let key = skey(inner, guest, &sid);
            { let mut m = inner.sess.lock().unwrap();
              if let Some(s) = m.get_mut(&key).filter(|s| !s.done) { add_sink(s, no, tx); s.last_writer = Some(no); return Ok(json!({ "attached": true, "next": s.next, "epoch": s.epoch })) } }
            // a session belongs to this machine: any trusted device shows it, sends to it, and finds it in the list
            inner.sess.lock().unwrap().remove(&format!("{guest}/{sid}"));
            // its count of whole messages goes on from what the list has (devices compare it to know what they missed)
            let base = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).map(|e| e.rev).unwrap_or(0);
            // (0.9.10) the project's own account, when the device sends one (else the machine's choice for this device)
            // (0.10.0) kept here for the project (the device's choice lives on the machine: its automations, team tasks
            // and a start after a restart use it too, with no device connected)
            let proj = opts.as_ref().map(|o| o.project.trim_end_matches('/').to_string()).filter(|p| p.starts_with('/') && !p.split('/').any(|c| c == "..")).unwrap_or_else(|| cwd.trim_end_matches('/').to_string());
            if let Some(o) = opts.as_ref() {
                let choice = if !o.acct.trim().is_empty() { Some(ProjAcct { key: o.acct.trim().to_string(), label: o.acct_label.clone(), own: false, ..Default::default() }) } else if o.acct_own { Some(ProjAcct { own: true, ..Default::default() }) } else { None };
                set_proj_acct(inner, guest, &proj, choice);
            }
            // (0.11.0) a session restarted by another person (the owner, or anyone when it is shared) stays its person's,
            // on their account: nobody's session changes hands or account quietly
            let cred_dev = known.as_ref().map(|e| e.by_id.clone()).filter(|b| !b.is_empty() && inner.cfg.lock().unwrap().server && !inner.cfg.lock().unwrap().same_person(guest, b)).unwrap_or_else(|| guest.to_string());
            let cred = cred_for_project(inner, &cred_dev, &proj)?;
            let account = match &cred { Cred::Key(_, who) => who.clone(), Cred::Login => "the server's login".to_string() };
            spawn_claude(inner, &sid, &sid, &args, &cwd, &model, no, tx, base, &cred, &proj)?;
            let acct_key = inner.sess.lock().unwrap().get(&sid).map(|s| s.acct.clone()).unwrap_or_default();
            let epoch = inner.sess.lock().unwrap().get_mut(&sid).map(|s| { s.last_writer = Some(no); s.epoch }).unwrap_or(0);
            let by = inner.guests.lock().unwrap().get(&no).map(|g| g.0.clone()).unwrap_or_default();
            let (now, effort, mode) = match &opts { Some(o) => (now_ms(), o.effort.clone(), o.mode.clone()), None => (now_ms(), arg_after(&args, "--effort"), if args.iter().any(|a| a == "--dangerously-skip-permissions") { "bypassPermissions".into() } else { arg_after(&args, "--permission-mode") }) };
            let resume = arg_after(&args, "--resume");
            // Tern's hidden helpers are not sessions anyone shows
            if sid.contains('~') { return Ok(json!({ "started": true, "epoch": epoch })) }
            // what the typed start says it belongs to (G2: no later note needed)
            let (tp, tt, tr) = opts.as_ref().map(|o| (o.project.clone(), o.title.clone(), o.role.clone())).unwrap_or_default();
            let tp = if tp.starts_with('/') && !tp.split('/').any(|c| c == "..") { tp.trim_end_matches('/').to_string() } else { String::new() };
            let tt: String = tt.chars().filter(|c| !c.is_control()).take(200).collect();
            let tr: String = tr.chars().filter(|c| !c.is_control()).take(200).collect();
            reg_edit(inner, |v| match v.iter_mut().find(|e| e.sid == sid) {
                // (what the machine already has stays: a start only fills in what it lacks, as sess_note does)
                Some(e) => { if !tp.is_empty() && e.project.is_empty() { e.project = tp.clone(); } if !tt.is_empty() && e.title.is_empty() { e.title = tt.clone(); } if !tr.is_empty() && e.role.is_empty() { e.role = tr.clone(); } e.cwd = cwd.clone(); e.last = now; if cred_dev == guest { e.by_id = guest.to_string(); } e.account = account.clone(); // (0.14.1) a device's typed start says the session's model and effort, Default (empty) too
                    if typed || !model.is_empty() { e.model = model.clone(); } if typed || !effort.is_empty() { e.effort = effort.clone(); } if !mode.is_empty() { e.mode = mode.clone(); } if !resume.is_empty() { e.claude_id = resume.clone(); } e.acct_key = acct_key.clone(); }
                None => v.push(RegEntry { sid: sid.clone(), cwd: cwd.clone(), model: model.clone(), effort: effort.clone(), mode: mode.clone(), claude_id: resume, last: now, by, by_id: guest.to_string(), account: account.clone(), project: tp.clone(), title: tt.clone(), role: tr.clone(), acct_key: acct_key.clone(), ..Default::default() }),
            });
            { let (i, g, t) = (inner.clone(), guest.to_string(), format!("{} · {} · {}", if tp.is_empty() { cwd.clone() } else { tp.clone() }, account, if mode.is_empty() { "manual".to_string() } else { mode.clone() })); std::thread::spawn(move || super::serverpeople::log(&i, &g, "session-started", &t)); }
            json!({ "started": true, "epoch": epoch })
        }
        Op::Send { sid, line } => {
            let key = skey(inner, guest, &sid);
            // (0.11.0) typing and answering its questions: its person, the owner, or anyone when shared
            if key == sid { may_drive_sess(inner, guest, &sid)?; }
            // (0.11.0) the activity log: a message written into another person's session (not what it said)
            if key == sid && line.contains("\"type\":\"user\"") { if let Some(e) = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid) { if !e.by_id.is_empty() && !inner.cfg.lock().unwrap().same_person(guest, &e.by_id) { let (i, g, t) = (inner.clone(), guest.to_string(), format!("{}'s session {}", person_of(inner, &e.by_id), if e.title.is_empty() { sid.clone() } else { e.title.clone() })); std::thread::spawn(move || super::serverpeople::log(&i, &g, "wrote-in", &t)); } } }
            // (0.11.0) the owner's spending cap on the company key, for a new turn
            if key == sid && line.contains("\"type\":\"user\"") && !is_owner(inner, guest) {
                let cap = inner.cfg.lock().unwrap().team.cap_cents;
                if cap > 0 && reg_load(&inner.dir).iter().any(|e| e.sid == sid && e.account == "the company key") {
                    let me = person_of(inner, guest);
                    let spent = company_spend_cents(inner, &me);
                    if spent >= cap { return Err(format!("cap:Your spending on the company key this month reached the owner's cap (${:.2}). Use your own key, or ask the owner.", cap as f64 / 100.0)) }
                }
            }
            if key == sid && line.contains("\"type\":\"user\"") && !is_owner(inner, guest) && uses_owner_login(inner, &sid) { return Err("This session runs on the server owner's Claude login: as a member you can watch it, not write to it. Start a session of your own (it runs on your key or the company key).".into()) }
            // (0.14.1) a new model for a running session: the machine's list keeps it, so a start the machine makes itself
            // (after an update, for a task or a report) starts with it, not with the model of the session's first start
            if key == sid && line.contains("set_model") { if let Ok(j) = serde_json::from_str::<serde_json::Value>(&line) { if j["type"] == "control_request" && j["request"]["subtype"] == "set_model" {
                let m = j["request"]["model"].as_str().filter(|m| !crate::core::models::is_default(m)).unwrap_or("").to_string(); reg_touch(inner, &sid, |e| e.model = m); } } }
            let mut m = inner.sess.lock().unwrap();
            let s = m.get_mut(&key).filter(|s| !s.done).ok_or("not-running")?;
            if line.contains("\"type\":\"user\"") { s.busy = true; }
            let echo = if key == sid { super::proto::echo_line(guest, &line) } else { None };
            if line.contains("\"type\":\"user\"") { s.last_writer = Some(no); s.touched.clear();
                // the machine's copy of the conversation has it (a turn's answer is what came after it)
                if let Ok(j) = serde_json::from_str::<serde_json::Value>(&line) { if j["type"] == "user" { let c = &j["message"]["content"]; let t = c.as_str().map(String::from).unwrap_or_else(|| c.as_array().map(|a| a.iter().filter_map(|b| b["text"].as_str()).collect::<Vec<_>>().join("\n")).unwrap_or_default());
                    s.convo.get_or_insert_with(Default::default).msgs.push(crate::core::claude::Msg::User { text: t, images: vec![] }); } } }
            // an answer to a question: it no longer waits (a device that joins later is not asked again)
            if line.contains("\"control_response\"") { if let Ok(j) = serde_json::from_str::<serde_json::Value>(&line) { let rid = j["response"]["request_id"].as_str().unwrap_or(""); s.waiting.retain(|(r, _)| r != rid); } }
            let mut b = line.into_bytes(); b.push(b'\n');
            s.stdin.as_ref().ok_or("not-running")?.send(b).map_err(|_| "not-running".to_string())?;
            // the other devices showing it see the message (or the answer) too
            if let Some(e) = echo { s.next += 1; let seq = s.next; let ev = SessEv::Line(e); fan_out(s, &sid, seq, &ev, Some(no)); keep(s, seq, ev); }
            json!(true)
        }
        Op::Call { f, args } if f == "sessions" => sessions_of(inner, args["root"].as_str().unwrap_or(""), guest),
        // this device's own Claude API key (kept in memory only; "" forgets it)
        // a session's conversation as this machine has it (0.7.0): any client shows it as it is, nothing to rebuild
        Op::Call { f, args } if f == "conversation" => {
            let sid = args["sid"].as_str().unwrap_or("").to_string();
            let e = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).ok_or("No such session here")?;
            json!(blocking(move || Ok(conversation_of(&e))).await?)
        }
        // how this machine is doing (0.7.0): load, memory, disk; devices show it, and warn before the disk is full
        Op::Call { f, .. } if f == "machine" => { let i2 = inner.clone(); json!(blocking(move || Ok(machine_load(&i2))).await?) }
        // the browser on this server (0.7.1): owners turn it on or off from a device; it is set up here
        Op::Call { f, args } if f == "browser_set" => {
            if !inner.cfg.lock().unwrap().server { return Err("The browser on the server is a Tern Server's setting".into()) }
            if !is_owner(inner, guest) && !inner.cfg.lock().unwrap().team.members_switches { return Err("Only the server's owner can change the browser on the server".into()) }
            let on = args["on"].as_bool().unwrap_or(true);
            // setting it up takes a minute or more: it goes on here, and every project's people hear when it is ready
            if on && !crate::core::browser::installed() {
                if let Err(e) = blocking(|| Ok::<_, String>(crate::core::browser::node_ok())).await? { return Err(format!("On this server: {e}")) }
                let i2 = inner.clone();
                std::thread::spawn(move || {
                    let r = crate::core::server::set_browser(true, |_| {});
                    let (title, text) = match r { Ok(m) => (format!("The browser on the server is ready on {}", i2.name), m), Err(e) => (format!("The browser on the server could not be installed on {}", i2.name), e) };
                    let roots: std::collections::BTreeSet<String> = reg_load(&i2.dir).into_iter().map(|e| if e.project.is_empty() { e.cwd } else { e.project }).collect();
                    if roots.is_empty() { notify_ui(&i2, &title, &text); }
                    for r in roots { super::serverteam::notice(&i2, &r, &title, &text, ""); }
                });
                json!("Installing Chromium there (a minute or two): you get a notice when the browser is ready")
            } else { json!(blocking(move || crate::core::server::set_browser(on, |_| {})).await?) }
        }
        // (0.8.2) connectors and automations: cards from anywhere become runs; results go back through the outbox
        Op::Call { f, .. } if f == "auto2_list" => {
            let owner = is_owner(inner, guest);
            let autos: Vec<super::serverauto2::Auto2> = super::serverauto2::automations(inner).into_iter().filter(|a| owner || a.by == guest).map(|mut a| { a.when.secret.clear(); a }).collect();
            let conns: Vec<super::serverauto2::Connector> = super::serverauto2::connectors(inner).into_iter().filter(|c| super::serverauto2::may_use(inner, c, guest))
                // (0.13.0) worked out here, where its programs are; the device only shows it
                .map(|mut c| { c.sig_now = c.sig(); c.waiting = c.waits(); c }).collect();
            // what waits to go out: only the automation's maker (and the owner) see it and may send it
            let mine: Vec<String> = autos.iter().filter(|a| owner || a.by == guest).map(|a| a.id.clone()).collect();
            let outbox: Vec<super::serverauto2::Out> = super::serverauto2::outbox(inner).into_iter().filter(|o| mine.contains(&o.automation)).collect();
            // (0.13.0) each connector's secrets (set or not, never a value) and each automation's spend today
            let secrets: serde_json::Map<String, serde_json::Value> = conns.iter().map(|c| (c.id.clone(), json!(super::serverauto2::secrets_state(inner, c)))).collect();
            let spent: serde_json::Map<String, serde_json::Value> = autos.iter().map(|a| (a.id.clone(), json!(super::serverauto2::spent_today(inner, a)))).collect();
            json!({ "automations": autos, "connectors": conns, "outbox": outbox, "paused": super::serverauto2::paused(inner), "hook_port": crate::core::server::hook_port(), "owner": owner, "secrets": secrets, "spent": spent, "notify": super::serverauto2::notify_of(inner, guest) })
        }
        Op::Call { f, args } if f == "auto2_secret" => {
            let a = super::serverauto2::get(inner, args["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
            if a.by != guest && !is_owner(inner, guest) { return Err("Only who made it (or the machine's owner) sees its secret".into()) }
            json!(a.when.secret)
        }
        Op::Call { f, args } if f == "auto2_save" => { let a: super::serverauto2::Auto2 = serde_json::from_value(args["automation"].clone()).map_err(|e| format!("Not an automation: {e}"))?; { let saved = super::serverauto2::save(inner, a, guest, args["person"] == true)?; let mut v = json!(saved); if let Some(c) = super::serverauto2::cost_words(&saved) { v["cost"] = c.into(); } v } }
        Op::Call { f, args } if f == "auto2_delete" => { super::serverauto2::delete(inner, args["id"].as_str().unwrap_or(""), guest)?; json!(true) }
        Op::Call { f, args } if f == "auto2_run" => {
            let a = super::serverauto2::get(inner, args["id"].as_str().unwrap_or("")).ok_or("No such automation")?;
            if a.by != guest && !is_owner(inner, guest) { return Err("Only who made it (or the machine's owner) starts it".into()) }
            if super::serverauto2::paused(inner) { return Err("Everything is paused on this machine".into()) }
            let mut c: super::serverauto2::Card = serde_json::from_value(args["card"].clone()).unwrap_or_else(|_| super::serverauto2::Card { id: format!("hand-{}", now_ms()), title: format!("{} (by hand)", a.name), ..Default::default() });
            // started by its maker (or the owner): trusted, whatever author the card names
            c.author = super::serverauto2::BY_HAND.into();
            json!(super::serverauto2::take_by_hand(inner, &a, &c))
        }
        // (0.9.8) what Tern needs on this machine, checked here (Settings → Tools on any device)
        Op::Call { f, .. } if f == "tools" => json!(blocking(|| Ok::<_, String>(crate::core::tools::check())).await?),
        // (0.9.6) whether members may use this machine's network (any address): read by anyone, set by an owner
        Op::Call { f, args } if f == "net_members" => {
            if let Some(on) = args["on"].as_bool() { if !is_owner(inner, guest) && !inner.cfg.lock().unwrap().team.members_switches { return Err("Only the machine's owner decides who may use its network".into()) } let fresh = HostCfg::edit_in(&inner.dir, |c| c.net_members = on); apply_cfg(inner, fresh); }
            json!({ "on": inner.cfg.lock().unwrap().net_members, "owner": is_owner(inner, guest) })
        }
        // (0.11.0) an automation's folder: its files, its programs' last lines; written by Claude (or the person's editor),
        // approved only by a person (never through Claude's tool: the device says who taps)
        Op::Call { f, args } if f == "auto2_folder" => {
            let id = args["id"].as_str().unwrap_or("").to_string();
            let a = super::serverauto2::get(inner, &id).ok_or("No such automation")?;
            match args["op"].as_str().unwrap_or("list") {
                "read" => { let rel = args["path"].as_str().unwrap_or(""); if rel.is_empty() || rel.split('/').any(|c| c == ".." || c.is_empty()) { return Err("A path inside its folder".into()) } json!(std::fs::read_to_string(super::serverauto2::folder(inner, &id).join(rel)).map_err(|e| e.to_string())?) }
                "write" => json!(super::serverauto2::folder_write(inner, &id, args["path"].as_str().unwrap_or(""), args["text"].as_str().unwrap_or(""), guest)?),
                "approve" => { if args["by_person"] != true { return Err("Approving is the person's (Agents → the automation → Approve)".into()) } json!(super::serverauto2::approve(inner, &id, guest)?) }
                _ => json!({ "folder": super::serverauto2::folder(inner, &id).to_string_lossy(), "files": super::serverauto2::folder_list(inner, &id).into_iter().map(|(p, n)| json!({ "path": p, "size": n })).collect::<Vec<_>>(), "approved": super::serverauto2::approved_now(inner, &a), "running": super::serverprocs::running(&id), "last": super::serverprocs::last_lines(&id) }),
            }
        }
        Op::Call { f, args } if f == "auto2_set_on" => json!(super::serverauto2::set_on(inner, args["id"].as_str().unwrap_or(""), args["on"] == true, guest)?),
        Op::Call { f, args } if f == "auto2_pause" => { if !is_owner(inner, guest) { return Err("Only the machine's owner stops every automation".into()) } super::serverauto2::pause(inner, args["on"] == true); json!(true) }
        Op::Call { f, args } if f == "conn_save" => { let c: super::serverauto2::Connector = serde_json::from_value(args["connector"].clone()).map_err(|e| format!("Not a connector: {e}"))?; json!(super::serverauto2::conn_save_as(inner, c, guest, args["person"] == true)?) }
        Op::Call { f, args } if f == "conn_approve" => { super::serverauto2::conn_approve(inner, args["id"].as_str().unwrap_or(""), args["sig"].as_str().unwrap_or(""), guest)?; json!(true) }
        // (0.8.1) Variables: names, kinds and descriptions for everyone let in; values of secrets never; changes by the
        // machine's owner (a person on a device: never Claude, whose tools only ask through a form)
        Op::Call { f, args } if f == "vars_list" => {
            let conns: Vec<(String, Vec<String>)> = super::serverauto2::connectors(inner).into_iter().map(|c| (c.name.clone(), c.grants())).collect();
            let own = is_owner(inner, guest);
            // what Claude asked the owner (a sign-in's code, a host to approve): the owner's devices only
            json!({ "vars": super::vars::list(&super::serverauto2::agents_dir(inner), args["root"].as_str().unwrap_or(""), &conns), "owner": own, "requests": if own { json!(super::vars_asks::list(inner)) } else { json!([]) } })
        }
        Op::Call { f, args } if f == "vars_set" => {
            if !is_owner(inner, guest) { return Err("Only the machine's owner sets its variables".into()) }
            let who = guest_name(inner, guest);
            let v = super::vars::set(&super::serverauto2::agents_dir(inner), args["name"].as_str().unwrap_or(""), args["value"].as_str().unwrap_or(""), args["secret"].as_bool(), args["desc"].as_str(), args["help"].as_str(), args["scope"].as_str().unwrap_or(""), &who)?;
            super::vars_asks::answered(inner, &v.name);
            json!(v)
        }
        Op::Call { f, args } if f == "vars_describe" => {
            if !is_owner(inner, guest) { return Err("Only the machine's owner changes its variables".into()) }
            let hosts = args["hosts"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect());
            super::vars::describe(&super::serverauto2::agents_dir(inner), args["name"].as_str().unwrap_or(""), args["scope"].as_str().unwrap_or(""), args["desc"].as_str(), args["help"].as_str(), hosts, &guest_name(inner, guest))?; json!(true)
        }
        Op::Call { f, args } if f == "vars_remove" => {
            if !is_owner(inner, guest) { return Err("Only the machine's owner removes its variables".into()) }
            super::vars::remove(&super::serverauto2::agents_dir(inner), args["name"].as_str().unwrap_or(""), args["scope"].as_str().unwrap_or(""), &guest_name(inner, guest))?; json!(true)
        }
        Op::Call { f, args } if f == "vars_audit" && !is_owner(inner, guest) => { let _ = args; return Err("Only the machine's owner reads its variables' history".into()) }
        Op::Call { f, args } if matches!(f.as_str(), "vars_ask" | "vars_ask_drop" | "vars_ask_state" | "signin_paste" | "signin_cancel" | "ask_answer") && !is_owner(inner, guest) => { let _ = args; return Err("Only the machine's owner answers what Claude asks here".into()) }
        // (0.8.1) an approval Claude's call is waiting for (a secret to a new host, a sign-in Tern does not know): on
        // every owner's device; the first answer counts
        Op::Call { f, args } if f == "ask_answer" => { let (i2, a2) = (inner.clone(), args.clone()); json!(super::vars_asks::answer(&i2, a2["id"].as_str().unwrap_or(""), a2["yes"] == true, &guest_name(inner, guest))?) }
        Op::Call { f, args } if f == "vars_audit" => { json!(super::vars::audit_of(&super::serverauto2::agents_dir(inner), args["name"].as_str().unwrap_or(""), 50)) }
        // a form Claude asks for (shown on every device let in; answered with vars_set, or dropped)
        Op::Call { f, args } if f == "vars_ask" => { json!(super::vars_asks::ask(inner, &args, &guest_name(inner, guest))?) }
        Op::Call { f, args } if f == "vars_ask_drop" => { super::vars_asks::drop(inner, args["id"].as_str().unwrap_or("")); json!(true) }
        Op::Call { f, args } if f == "vars_ask_state" => { json!(super::vars_asks::state(inner, args["id"].as_str().unwrap_or(""))) }
        // a sign-in through a browser, run here, its link and code shown on every device (owner only: it signs this
        // machine in)
        Op::Call { f, args } if f == "signin_start" => {
            if !is_owner(inner, guest) { return Err("Only the machine's owner signs it in to other services".into()) }
            match args["recipe"].as_str().and_then(super::signin::recipe) {
                Some((cmd, tool)) => json!({ "id": super::signin::start(inner, cmd, tool, args["why"].as_str().unwrap_or(""), &guest_name(inner, guest))? }),
                // a command Tern does not know: the person approves it first (on any of their devices)
                None => {
                    let cmd: Vec<String> = args["cmd"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
                    if cmd.is_empty() { return Err("Say a recipe or the command".into()) }
                    json!({ "approve": super::vars_asks::approval(inner, "Sign this machine in?", &format!("Claude wants to run this sign-in here: {}", cmd.join(" ")), json!({ "kind": "signin", "cmd": cmd, "tool": args["tool"], "why": args["why"] }), &guest_name(inner, guest)) })
                }
            }
        }
        Op::Call { f, args } if f == "signin_paste" => { super::signin::paste(inner, args["id"].as_str().unwrap_or(""), args["text"].as_str().unwrap_or(""))?; json!(true) }
        Op::Call { f, args } if f == "signin_cancel" => { super::signin::cancel(inner, args["id"].as_str().unwrap_or("")); json!(true) }
        // a web call for Claude with {{NAME}} filled in here: a secret goes only to its hosts; the answer is masked
        Op::Call { f, args } if f == "vars_http" => {
            if !is_owner(inner, guest) { return Err("Only the machine's owner's sessions use its variables".into()) }
            let (i2, a2) = (inner.clone(), args.clone());
            let r = blocking(move || super::vars::http(&super::serverauto2::agents_dir(&i2), &a2)).await?;
            // a secret to a host it never went to: the person approves it on their device (then Claude calls again)
            if r["needs_approval"] == true {
                let names: Vec<String> = serde_json::from_value(r["names"].clone()).unwrap_or_default();
                let host = r["host"].as_str().unwrap_or("").to_string();
                let id = super::vars_asks::approval(inner, "Send a secret to a website?", &format!("Claude's call would send {} to {host}. Allow it only if that is where it belongs.", names.join(", ")), json!({ "kind": "hosts", "names": names, "host": host, "root": args["root"] }), &guest_name(inner, guest));
                json!({ "needs_approval": true, "approve": id, "host": host })
            } else { r }
        }
        Op::Call { f, args } if f == "conn_secret_set" => { super::serverauto2::secret_set(inner, args["id"].as_str().unwrap_or(""), args["name"].as_str().unwrap_or(""), args["value"].as_str().unwrap_or(""), guest)?; json!(true) }
        // (0.13.0) Try it: the MCP server's tools, each marked reads or changes
        Op::Call { f, args } if f == "conn_try" => { let (i2, g2) = (inner.clone(), guest.to_string()); let id = args["id"].as_str().unwrap_or("").to_string(); json!(blocking(move || super::serverauto2::conn_tools(&i2, &id, &g2)).await?) }
        // (0.13.0) Add: what the person pasted (a URL, a command, any app's JSON, a claude mcp add line, Codex TOML)
        Op::Call { f, args } if f == "conn_add" => {
            if is_viewer(inner, guest) { return Err(VIEWER_NO.into()) }
            json!(super::serverauto2::conn_add(inner, args["text"].as_str().unwrap_or(""), args["name"].as_str().unwrap_or(""), guest, args["person"] == true)?)
        }
        // (0.13.0) a session in a window of this machine's own device finished a turn ("when a session finishes")
        Op::Call { f, args } if f == "auto2_session_done" => {
            if !is_owner(inner, guest) || is_viewer(inner, guest) { return Err("Only the machine's owner says that".into()) }
            let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
            let files: Vec<String> = args["files"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).take(500).collect()).unwrap_or_default();
            let (i2, root, sid, title, answer) = (inner.clone(), s("root"), s("sid"), s("title"), s("answer"));
            std::thread::spawn(move || super::serverauto2::session_ended(&i2, &root, &sid, &title, &answer, &files));
            json!(true)
        }
        Op::Call { f, args } if f == "conn_delete" => { super::serverauto2::conn_delete(inner, args["id"].as_str().unwrap_or(""), guest)?; json!(true) }
        Op::Call { f, args } if f == "outbox_act" => json!(super::serverauto2::out_act(inner, args["id"].as_str().unwrap_or(""), args["op"].as_str().unwrap_or(""), guest)?),
        // (0.8.1) runs: the machine's queue and path (Agents → Runs); each device sees every run here
        Op::Call { f, .. } if f == "agents_list" => {
            // (0.8.x) a member sees their own runs; the owner sees all
            let owner = is_owner(inner, guest);
            json!({ "runs": super::serverruns::listed(inner, super::serverruns::all(inner).into_iter().filter(|r| owner || r.by == guest).take(200).collect()), "limits": super::serverruns::limits(inner) })
        }
        Op::Call { f, args } if f == "agents_task" => {
            if super::serverauto2::paused(inner) { return Err("Everything is paused on this machine".into()) }
            let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
            // (0.8.0) the project's checks, from this Mac's Tern (this Mac's engine: the window keeps them); an owner only
            if let (Some(c), true) = (args["checks"].as_array(), is_owner(inner, guest)) {
                let c: Vec<String> = c.iter().filter_map(|x| x.as_str().map(String::from)).filter(|x| !x.trim().is_empty()).take(20).collect();
                let (fix, limit) = (args["checks_fix"].as_u64().unwrap_or(0).min(5) as u32, args["checks_limit"].as_u64().unwrap_or(0).min(120) as u32);
                super::serverteam::edit(inner, &s("root"), |t| { t.checks = c; t.checks_fix = fix; t.checks_limit = limit; });
            }
            json!(super::serverruns::task(inner, &s("root"), &s("title"), &s("text"), guest, args["worktree"] != false, &s("model"))?)
        }
        Op::Call { f, args } if f == "agents_notify" => {
            // (0.8.4) how this person is told while away: through a connector that can send, with quiet hours
            if args["set"].is_object() { json!(super::serverauto2::notify_set(inner, guest, args["set"].clone())?) } else { json!(super::serverauto2::notify_of(inner, guest)) }
        }
        Op::Call { f, .. } if f == "agents_usage" => json!(super::serverruns::usage(inner, if is_owner(inner, guest) { None } else { Some(guest) })),
        Op::Call { f, args } if f == "agents_trail" => {
            let id = args["id"].as_str().unwrap_or("");
            if !is_owner(inner, guest) && super::serverruns::get(inner, id).is_some_and(|r| r.by != guest) { return Err("That run is someone else's".into()) }
            json!(super::serverruns::trail_of(inner, id))
        }
        Op::Call { f, args } if f == "agents_act" => json!(super::serverruns::act(inner, args["id"].as_str().unwrap_or(""), args["op"].as_str().unwrap_or(""), guest)?),
        Op::Call { f, args } if f == "agents_limits" => {
            if args["limits"].is_object() {
                if !is_owner(inner, guest) { return Err("Only the machine's owner changes its limits".into()) }
                // what is sent changes; the rest stays as it is
                let mut cur = serde_json::to_value(super::serverruns::limits(inner)).unwrap_or_default();
                if let (Some(c), Some(n)) = (cur.as_object_mut(), args["limits"].as_object()) { for (k, v) in n { c.insert(k.clone(), v.clone()); } }
                let l: super::serverruns::Limits = serde_json::from_value(cur).map_err(|e| e.to_string())?;
                json!(super::serverruns::set_limits(inner, l))
            } else { json!(super::serverruns::limits(inner)) }
        }
        // (0.7.5) this device's running sessions on another account than the one it chose now: listed (dry), or their
        // Claude ended so the next message starts it on the new one (the conversation goes on; what runs now stops)
        Op::Call { f, args } if f == "my_restart" => {
            let stale = stale_sessions(inner, guest);
            if args["dry"] != false { return Ok(json!({ "count": stale.len(), "titles": stale.iter().map(|x| x.1.clone()).collect::<Vec<_>>() })) }
            for (sid, _) in &stale { end_session(inner, sid, sid, None); }
            json!({ "count": stale.len() })
        }
        Op::Call { f, args } if f == "my_zone" => { set_zone(inner, guest, args["tz"].as_str().unwrap_or("")); json!(true) }
        // (0.9.10) which Claude account this device's sessions use here, as this machine decides it (the chip shows this)
        // (0.10.0) the device's own Claude account for each of its projects here (sent when they change and when it
        // connects): the machine uses them for what it starts by itself
        Op::Call { f, args } if f == "my_projects" => { set_proj_accts(inner, guest, &args["projects"], args["keep"] == true); json!(true) }
        Op::Call { f, .. } if f == "my_account" => match cred_for(inner, guest) {
            Ok(Cred::Key(_, label)) => json!({ "kind": "key", "label": label }),
            Ok(Cred::Login) => json!({ "kind": "login" }),
            Err(e) => json!({ "kind": "none", "why": e }),
        },
        Op::Call { f, args } if f == "my_key" => {
            let k = args["key"].as_str().unwrap_or("").trim().to_string();
            let label: String = args["label"].as_str().unwrap_or("").trim().chars().filter(|c| !c.is_control()).take(40).collect();
            if k.is_empty() { inner.keys.lock().unwrap().remove(guest); inner.key_names.lock().unwrap().remove(guest); } else { inner.keys.lock().unwrap().insert(guest.to_string(), k.clone()); inner.key_names.lock().unwrap().insert(guest.to_string(), label.clone()); }
            // (0.8.4) kept here when the person chose so (their automations go on after a restart); else in memory only
            if args["keep"] == true && !k.is_empty() { keep_key(inner, guest, Some((&k, &label))); } else { keep_key(inner, guest, None); }
            // tasks that waited for this person's key start now
            let i2 = inner.clone(); std::thread::spawn(move || super::serverteam::reconcile_waiting(&i2));
            // (0.7.5) what the device's Settings need to know: whether this device owns the server (its own login may
            // be used) and whether a company key is set (what "off" means for a member)
            json!({ "owner": is_owner(inner, guest), "company": company_key().is_some() })
        }
        // who used how much, this month and before (an estimate from Claude Code: the Console has the real figures)
        Op::Call { f, .. } if f == "usage" => {
            let mut v: serde_json::Value = std::fs::read_to_string(inner.dir.join("usage.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(json!({}));
            // (0.11.0) a member sees their own; the owner sees everyone's
            if !is_owner(inner, guest) { let c = inner.cfg.lock().unwrap(); if let Some(o) = v.as_object_mut() { for m in o.values_mut() { if let Some(rows) = m.as_object_mut() { rows.retain(|k, _| c.same_person(guest, k.split('|').next().unwrap_or(""))); } } } }
            v
        }
        // the project's team on this machine (0.6.5): what devices show, and what they do with it
        Op::Call { f, args } if f == "team_state" => json!(super::serverteam::load(inner, args["root"].as_str().unwrap_or(""))),
        Op::Call { f, args } if f == "team_send" => {
            let (i2, a2) = (inner.clone(), args.clone());
            let dev = guest.to_string();
            let t = blocking(move || super::serverteam::send_dev(&i2, a2["root"].as_str().unwrap_or(""), a2["from"].as_str().unwrap_or(""), a2["to"].as_str().unwrap_or(""), a2["title"].as_str().unwrap_or(""), a2["brief"].as_str().unwrap_or(""), &dev, a2["run"].as_str().map(String::from))).await?;
            json!(t)
        }
        // worktrees made, merged, removed and opened as pull requests here (0.6.7): only inside projects this machine has
        Op::Call { f, args } if f == "wt" => {
            let a = args.clone();
            let s = move |k: &str| a[k].as_str().unwrap_or("").to_string();
            let (root, path, branch) = (s("root"), s("path"), s("branch"));
            let (i3, g3) = (inner.clone(), guest.to_string());
            // only a project folder, only a worktree Tern made, only its own branch (a wrong path from any device never
            // removes or commits a folder that is not one)
            let bad = |p: &str| p.is_empty() || !p.starts_with('/') || p.split('/').any(|c| c == "..");
            if bad(&root) || !std::path::Path::new(&root).join(".git").exists() && !std::path::Path::new(&root).is_dir() { return Err("Not a project folder".into()) }
            if s("op") != "create" {
                let wd = crate::core::files::agents::wt_dir();
                if bad(&path) || !std::path::Path::new(&path).starts_with(&wd) || path.trim_end_matches('/') == wd.to_string_lossy().trim_end_matches('/') { return Err("Not a worktree Tern made".into()) }
                if !branch.starts_with("tern/") || branch.contains("..") || branch.contains(':') || branch.chars().any(|c| c.is_whitespace()) { return Err("Not a branch Tern made".into()) }
            }
            blocking(move || Ok(match s("op").as_str() {
                "create" => {
                    let w = super::wt::local_create_in(&root, &s("name"), &s("repo"))?;
                    // the session it is for (a window's ⎇): the machine keeps its worktree, so every device has it
                    let sid = s("sid");
                    if !sid.is_empty() && !sid.contains('/') && !sid.contains('~') {
                        let w2 = w.clone();
                        reg_edit(&i3, |v| match v.iter_mut().find(|e| e.sid == sid) {
                            Some(e) => { e.cwd = w2.path.clone(); e.project = root.clone(); e.wt = Some(w2); }
                            None => v.push(RegEntry { sid: sid.clone(), cwd: w2.path.clone(), project: root.clone(), title: s("name"), by_id: g3.clone(), last: now_ms(), wt: Some(w2), ..Default::default() }),
                        });
                    }
                    json!(w)
                }
                "merge" => { let r = crate::core::files::agents::wt_merge(root, path.clone(), s("branch"), s("message"))?;
                    // every device sees it merged
                    reg_edit(&i3, |v| for e in v.iter_mut() { if let Some(w) = e.wt.as_mut().filter(|w| w.path == path) { w.merged = true; } });
                    json!(r) }
                "remove" => { crate::core::files::agents::wt_remove(root, path, s("branch"))?; json!(true) }
                // (0.9.8) the person's own GitHub sign-in, for this call only (never kept or logged here)
                "pr" => { let t = s("gh_token"); if t.is_empty() { return Err("Sign in with GitHub on your device first: pull requests open in your name (update Tern there)".into()) } let (u, again) = super::wt::local_pr(&path, &s("base"), &s("branch"), &s("title"), &s("body"), &t)?; json!({ "url": u, "again": again }) }
                o => return Err(format!("No worktree action {o}")),
            })).await?
        }
        // the user's Claude setup (settings, CLAUDE.md, agents, skills, commands, output styles) copied here (0.6.7):
        // only what is missing; never a login. On a shared server only its owners change its Claude.
        Op::Call { f, args } if f == "claude_setup_put" => {
            if !is_owner(inner, guest) { return Err("Only the server's owner can change its Claude setup".into()) }
            let files: Vec<crate::core::serversetup::SetupFile> = serde_json::from_value(args["files"].clone()).map_err(|_| "No files (update Tern here)".to_string())?;
            let home = crate::core::serversetup::home().ok_or("No home folder here")?;
            let (added, kept) = blocking(move || crate::core::serversetup::apply_setup(&home, &files)).await?;
            json!({ "added": added, "kept": kept })
        }
        // (0.13.0) auto_state / auto_save / auto_act (the older automations of steps, 0.6.6) are gone
        Op::Call { f, args } if f == "team_new_session" => {
            let s = |k: &str| args[k].as_str().unwrap_or("").to_string();
            { let sid = super::serverteam::new_session_in(inner, &s("root"), &s("title"), &s("model"), &s("effort"), &s("mode"), &s("role"), guest, args["sid"].as_str(), args["worktree"] == true, &s("repo"))?;
                // with its worktree: the window shows where it works
                match reg_load(dir_of(inner)).into_iter().find(|e| e.sid == sid).and_then(|e| e.wt) { Some(w) => json!({ "sid": sid, "wt": w }), None => json!(sid) } }
        }
        Op::Call { f, args } if f == "inbox_act" => {
            let (i2, a2) = (inner.clone(), args.clone());
            let dev = guest.to_string();
            json!(blocking(move || super::serverteam::inbox_act_by(&i2, a2["root"].as_str().unwrap_or(""), a2["id"].as_str().unwrap_or(""), a2["op"].as_str().unwrap_or(""), a2["comment"].as_str().unwrap_or(""), Some(&dev))).await?)
        }
        // (0.16.0) Clear in a project's Completed
        Op::Call { f, args } if f == "now_clear" => {
            let (i2, a2, dev) = (inner.clone(), args.clone(), guest.to_string());
            let ids = |v: &serde_json::Value| v.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect::<Vec<_>>()).unwrap_or_default();
            json!(blocking(move || Ok::<_, String>(json!({ "kept": super::serverteam::clear(&i2, a2["root"].as_str().unwrap_or(""), &ids(&a2["items"]), &ids(&a2["runs"]), &dev) }))).await?)
        }
        Op::Call { f, args } if f == "team_cancel" => {
            let (i2, a2) = (inner.clone(), args.clone());
            json!(blocking(move || Ok::<_, String>(super::serverteam::cancel(&i2, a2["root"].as_str().unwrap_or(""), a2["sid"].as_str().unwrap_or(""), a2["task"].as_str(), a2["why"].as_str().unwrap_or("Cancelled")))).await?)
        }
        Op::Call { f, args } if f == "srv_tabs" => { forget_ended(inner); let m = inner.sess.lock().unwrap(); json!(tabs_of(inner, args["root"].as_str().unwrap_or("")).into_iter().filter_map(|t| { let s = m.get(&srv_key(&t.tid))?; let mut j = serde_json::to_value(&t).unwrap_or_default(); j["state"] = srv_tab_state(s).into(); Some(j) }).collect::<Vec<_>>()) }
        Op::Call { f, args } if f == "srv_tab_close" => { let tid = args["tid"].as_str().unwrap_or("").to_string(); inner.tabs.lock().unwrap().retain(|t| t.tid != tid); if let Some(mut s) = inner.sess.lock().unwrap().remove(&srv_key(&tid)) { if !s.done { end_terminal(&mut s); } } json!(true) }
        // (0.15.0) the plan windows of the account a session here runs with, as this machine last saw them (a device
        // shows them after its own restart, or one that never saw an answer)
        Op::Call { f, args } if f == "plan_limits" => {
            let sid = args["sid"].as_str().unwrap_or("").to_string();
            may_drive_sess(inner, guest, &sid)?;
            let key = skey(inner, guest, &sid);
            let acct = inner.sess.lock().unwrap().get(&key).map(|s| s.acct.clone()).filter(|a| !a.is_empty())
                .or_else(|| reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).map(|e| e.acct_key).filter(|a| !a.is_empty()));
            match acct { Some(a) => { let b = plan_book(inner); if crate::core::usage::seen(&b, &a) == Default::default() { crate::core::usage::load(&b); } serde_json::to_value(crate::core::usage::seen(&b, &a)).unwrap_or_default() } None => serde_json::Value::Null }
        }
        Op::Call { f, args } if f == "sess_note" => {
            let sid = args["sid"].as_str().unwrap_or("").to_string();
            may_drive_sess(inner, guest, &sid)?;
            // (0.11.0) "Let others type": only its person or the owner
            if let Some(on) = args["shared"].as_bool() {
                let mine = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).is_some_and(|e| e.by_id.is_empty() || is_owner(inner, guest) || inner.cfg.lock().unwrap().same_person(guest, &e.by_id));
                if !mine { return Err("Only the session's person (or the owner) can share it".into()) }
                reg_touch(inner, &sid, |e| e.shared = on);
                let (i, g, t) = (inner.clone(), guest.to_string(), sid.clone()); std::thread::spawn(move || super::serverpeople::log(&i, &g, if on { "session-shared" } else { "session-unshared" }, &t));
            }
            if !is_owner(inner, guest) && !inner.cfg.lock().unwrap().team.members_skip && args["mode"].as_str() == Some("bypassPermissions") { return Err("The server's owner turned off \"skip permissions\" for members".into()) }
            let txt = |k: &str| args[k].as_str().map(|t| t.chars().filter(|c| !c.is_control()).take(200).collect::<String>());
            // (0.11.0) a new name is Claude Code's name too (in its transcript here)
            if let Some(t) = txt("title").filter(|t| !t.trim().is_empty()) { if let Some(e) = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid && e.title != t && !e.claude_id.is_empty()) { let (c, id) = (e.cwd.clone(), e.claude_id.clone()); std::thread::spawn(move || crate::core::files::claude_title(&c, &id, &t)); } }
            reg_touch(inner, &sid, |e| { if let Some(t) = txt("title") { e.title = t; } if let Some(t) = txt("mode") { if !((e.role == "run" || e.role == "review") && t == "bypassPermissions") { e.mode = t; } } if let Some(t) = txt("effort") { e.effort = t; } if let Some(t) = txt("role").filter(|_| !(e.role == "run" || e.role == "review")) { e.role = t; } if let Some(t) = args["project"].as_str() { e.project = t.trim_end_matches('/').to_string(); } if let Some(t) = txt("claude_id") { if !t.is_empty() { e.claude_id = t; } } });
            json!(true)
        }
        Op::Call { f, args } if f == "sess_forget" => {
            let sid = args["sid"].as_str().unwrap_or("").to_string();
            if sid.contains('/') { return Err("not a session".into()) }
            may_drive_sess(inner, guest, &sid)?;
            // closed: its tasks are cancelled (whoever asked hears it), before it leaves the list
            if let Some(root) = super::serverteam::root_of(inner, &sid) { let (i, r, s2) = (inner.clone(), root, sid.clone()); blocking(move || Ok(super::serverteam::cancel(&i, &r, &s2, None, "Its session was closed"))).await?; }
            // (0.16.0) closed with work not merged: its rows keep the way back to the worktree
            // ("wt": false: the device discarded it)
            if args["wt"] != false { if let Some((e, w)) = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).and_then(|e| e.wt.clone().map(|w| (e, w))) {
                let (i, s2) = (inner.clone(), sid.clone());
                blocking(move || { let p = if e.project.is_empty() { e.cwd.clone() } else { e.project.clone() }; if std::path::Path::new(&w.path).is_dir() && !wt_merged(&p, &w).unwrap_or(w.merged) { if let Some(root) = super::serverteam::root_of(&i, &s2) { super::serverteam::edit(&i, &root, |st| crate::core::team::keep_worktree(&mut st.inbox, &s2, &w)); } } Ok(()) }).await?;
            } }
            reg_edit(inner, |v| v.retain(|e| e.sid != sid));
            // closed: its Claude ends too (every device showing it hears it)
            if let Some(mut s) = inner.sess.lock().unwrap().remove(&sid) { s.stdin.take(); if !s.done { let seq = s.next + 1; fan_out(&mut s, &sid, seq, &SessEv::Exited(-1), None); unsafe { libc::kill(s.pid as i32, libc::SIGTERM); } } }
            json!(true)
        }
        // update this Tern (asked from the other Mac): the window does it, after Claude is done here
        Op::Call { f, .. } if f == "update" => {
            // a Tern Server updates itself (tern-server update); a Mac's window updates its app
            if !inner.cfg.lock().unwrap().server && crate::core::update::running_app().is_none() { return Err("The other machine runs a development build of Tern: it cannot update itself".into()) }
            // (0.11.0) on a Tern Server, the owner (members only when the owner allows it)
            { let c = inner.cfg.lock().unwrap(); if c.server && !c.is_owner(guest) && !c.team.members_update { return Err("Only the server's owner can update or restart it".into()) } }
            let name = inner.guests.lock().unwrap().get(&no).map(|g| g.0.clone()).unwrap_or_default();
            { let (i, g) = (inner.clone(), guest.to_string()); std::thread::spawn(move || super::serverpeople::log(&i, &g, "update", "")); }
            (inner.ui)(HostEv::UpdateWanted { name }); json!("started")
        }
        // (0.8.2) Find / Replace in Files: a device's searches and undos are its own
        Op::Call { f, args } if crate::core::lsp_edit::HOST_CALLS.contains(&f.as_str()) => { let g = guest.to_string(); blocking(move || crate::core::lsp_edit::host_call(&g, &f, &args)).await? }
        Op::Call { f, args } if crate::core::textfind::HOST_CALLS.contains(&f.as_str()) => { let g = guest.to_string(); blocking(move || crate::core::textfind::host_call(&g, &f, &args)).await? }
        // (0.8.4) the memory of a device's language servers here (`ps` of each process)
        Op::Call { f, args } if f == "proc_rss" => {
            let pids: Vec<Option<u32>> = args["tids"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).map(|t| inner.sess.lock().unwrap().get(&format!("{guest}/proc:{t}")).filter(|x| !x.done).map(|x| x.pid)).collect();
            blocking(move || Ok(json!(pids.into_iter().map(|p| p.and_then(crate::core::lsp_recipes::rss_kb)).collect::<Vec<_>>()))).await?
        }
        // (0.18.1) what still runs in a device's terminals here (asked before their tabs close): its own, and the tabs this
        // machine opened itself; one that ended runs nothing
        Op::Call { f, args } if f == "term_running" => {
            let pids: Vec<Option<u32>> = args["tids"].as_array().into_iter().flatten().filter_map(|t| t.as_str()).map(|t| { let k = skey(inner, guest, &format!("pty:{t}")); inner.sess.lock().unwrap().get(&k).filter(|x| !x.done).map(|x| x.pid) }).collect();
            blocking(move || Ok(json!(crate::core::termbusy::running(&pids)))).await?
        }
        // (0.11.0) Docker Auto is machine-wide: the owner's (members when the owner allows it)
        Op::Call { f, args } if f == "dbstore" && args["op"] == "dk_allow" && !is_owner(inner, guest) && !inner.cfg.lock().unwrap().team.members_switches => return Err("Only the server's owner can change Docker's Auto".into()),
        // (0.11.0) Ask to join another person's session; its person answers (Let them type = shared)
        Op::Call { f, args } if f == "join_ask" || f == "join_answer" => {
            let sid = args["sid"].as_str().unwrap_or("").to_string();
            let e = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).ok_or("No such session here")?;
            if f == "join_ask" {
                if is_viewer(inner, guest) { return Err(VIEWER_NO.into()) }
                let me = person_of(inner, guest);
                { let mut g = JOIN_ASKS.lock().unwrap_or_else(|e| e.into_inner()); let v = g.get_or_insert_with(HashMap::new).entry(sid.clone()).or_default(); if !v.contains(&me) { v.push(me.clone()); } }
                let (i, g2, t) = (inner.clone(), guest.to_string(), sid.clone()); std::thread::spawn(move || super::serverpeople::log(&i, &g2, "asked-to-join", &t));
                json!(true)
            } else {
                let mine = e.by_id.is_empty() || is_owner(inner, guest) || inner.cfg.lock().unwrap().same_person(guest, &e.by_id);
                if !mine { return Err("Only the session's person answers".into()) }
                if let Some(m) = JOIN_ASKS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { m.remove(&sid); }
                if args["yes"] == true { reg_touch(inner, &sid, |e| e.shared = true); let (i, g2, t) = (inner.clone(), guest.to_string(), sid.clone()); std::thread::spawn(move || super::serverpeople::log(&i, &g2, "session-shared", &t)); }
                json!(true)
            }
        }
        // (0.11.0) Commit: every changed file with a tick; files another person's session changed in its last turn start
        // unticked, with their name
        Op::Call { f, args } if f == "commit_plan" => {
            let root = args["root"].as_str().unwrap_or("").to_string();
            if root.is_empty() || !root.starts_with('/') || root.split('/').any(|c| c == "..") { return Err("Not a project folder".into()) }
            let mut v = blocking({ let r = root.clone(); move || crate::core::files::commit_plan_here(&r) }).await?;
            let theirs: Vec<(String, String)> = { let m = inner.sess.lock().unwrap(); let reg = reg_load(&inner.dir); let c = inner.cfg.lock().unwrap();
                reg.iter().filter(|e| !e.by_id.is_empty() && !c.same_person(guest, &e.by_id)).filter_map(|e| m.get(&e.sid).map(|s| (s.touched.clone(), c.person_of(&e.by_id)))).flat_map(|(t, p)| t.into_iter().map(move |f| (f, p.clone()))).collect() };
            for f in v.iter_mut() { if let Some((_, p)) = theirs.iter().find(|(t, _)| *t == f.path) { f.ticked = false; f.by = p.clone(); } }
            json!(v)
        }
        Op::Call { f, args } if f == "commit_files" => {
            let (root, msg, amend) = (args["root"].as_str().unwrap_or("").to_string(), args["msg"].as_str().unwrap_or("").to_string(), args["amend"] == true);
            if root.is_empty() || !root.starts_with('/') || root.split('/').any(|c| c == "..") { return Err("Not a project folder".into()) }
            let files: Vec<String> = args["files"].as_array().cloned().unwrap_or_default().iter().filter_map(|x| x.as_str().map(str::to_string)).collect();
            blocking(move || crate::core::files::commit_files_here(&root, &msg, &files, amend)).await?;
            json!(true)
        }
        // (0.11.0) database changes waiting for Commit on a shared connection are whose made them: the Commit / Roll back
        // bar says so, and only that person or the owner commits or rolls them back
        Op::Call { f, args } if f == "db" && inner.cfg.lock().unwrap().server => {
            let conn = args["cfg"]["id"].as_str().unwrap_or("").to_string();
            let op = args["req"]["op"].as_str().unwrap_or("").to_string();
            db_tx_guard(inner, guest, &conn, &op)?;
            let a2 = args.clone();
            let mut v = blocking(move || call("db", &a2)).await?;
            db_tx_after(inner, guest, &conn, &op, &mut v);
            v
        }
        Op::Call { f, args } if f == "team" || f == "team_set" => { let (i2, g) = (inner.clone(), guest.to_string()); blocking(move || super::serverpeople::call(&i2, &g, &f, &args)).await? }
        // (0.18.0) a path clicked in a terminal of this device: from the folder its shell is in now (after `cd`)
        Op::Call { f, mut args } if f == "open_target" => {
            let tid = args["tid"].as_str().unwrap_or("").to_string();
            let pid = (!tid.is_empty()).then(|| { let m = inner.sess.lock().unwrap(); m.get(&format!("{guest}/pty:{tid}")).or_else(|| m.get(&srv_key(&tid))).filter(|s| !s.done).map(|s| s.pid) }).flatten();
            blocking(move || { let at = |k: &str| args[k].as_str().unwrap_or("").to_string(); let (own, root) = (at("own"), at("root")); if let (Some(d), Some(n)) = (pid.and_then(|p| crate::core::opener::cwd_in(p, &[&own, &root])), args["near"].as_array_mut()) { n.insert(0, json!(d)); } call(&f, &args) }).await?
        }
        Op::Call { f, args } => { let g = guest.to_string(); let _ = g; blocking(move || call(&f, &args)).await? }
        Op::PtyOpen { tid, cwd, cmd, rows, cols, task_env, java_home, android_home } => {
            forget_ended(inner);
            // (0.11.0) the activity log: a terminal opened (never what is typed in it)
            if !tid.starts_with("pty:srv-") { let (i, g, t) = (inner.clone(), guest.to_string(), cwd.clone()); std::thread::spawn(move || super::serverpeople::log(&i, &g, "terminal", &t)); }
            // a tab this machine opened itself: shown with all its output so far (running or ended)
            if let Some(plain) = tid.strip_prefix("pty:").filter(|t| t.starts_with("srv-")) {
                let mut m = inner.sess.lock().unwrap();
                let s = m.get_mut(&srv_key(plain)).ok_or("This terminal tab is gone from the other machine")?;
                // its end comes last (a program it left behind may have written after the shell ended)
                let last = s.log.back().map(|x| x.0).unwrap_or(0);
                for (seq, ev) in s.log.iter().filter(|(_, e)| !matches!(e, SessEv::Exited(_))) { let _ = tx.send(Msg::Ev { sid: tid.clone(), seq: *seq, ev: ev.clone() }); }
                if let Some((_, e)) = s.log.iter().find(|(_, e)| matches!(e, SessEv::Exited(_))) { let _ = tx.send(Msg::Ev { sid: tid.clone(), seq: last + 1, ev: e.clone() }); }
                if !s.done { add_sink(s, no, tx); }
                return Ok(json!("attached"))
            }
            let key = format!("{guest}/{tid}");
            let running = inner.sess.lock().unwrap().get(&key).is_some_and(|s| !s.done);
            if running { if let Some(s) = inner.sess.lock().unwrap().get_mut(&key) { add_sink(s, no, tx); } return Ok(json!("attached")) }
            spawn_pty(inner, &key, &tid, &cwd, cmd.as_deref(), rows, cols, task_env.then_some((java_home.as_str(), android_home.as_str())), no, tx)?;
            json!("started")
        }
        Op::ProcOpen { tid, bin, args, cwd } => {
            forget_ended(inner);
            let key = format!("{guest}/{tid}");
            spawn_proc(inner, &key, &tid, &bin, &args, &cwd, no, tx)?;
            if let Some(x) = inner.sess.lock().unwrap().get_mut(&key) { x.small_log = true; }
            json!("started")
        }
        Op::PtyIn { tid, data } => {
            // tests: a far-away server (each answer late), and how many messages the keys took
            #[cfg(test)] { TEST_PTY_IN.fetch_add(1, std::sync::atomic::Ordering::Relaxed); let ms = TEST_PTY_DELAY_MS.load(std::sync::atomic::Ordering::Relaxed); if ms > 0 { tokio::time::sleep(std::time::Duration::from_millis(ms)).await; } }
            use base64::Engine;
            let b = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
            let key = skey(inner, guest, &tid);
            let left = {
                let mut m = inner.sess.lock().unwrap();
                let s = m.get_mut(&key).filter(|s| !s.done).ok_or("not-running")?;
                let i = s.stdin.as_ref().ok_or("not-running")?; i.send(b).map_err(|_| "not-running".to_string())?; i.left.clone()
            };
            if tid.starts_with("proc:") { let t = std::time::Instant::now(); while left.load(Ordering::Relaxed) > INPUT_WAITS && t.elapsed() < std::time::Duration::from_secs(2) { tokio::time::sleep(std::time::Duration::from_millis(20)).await; } }
            json!(true)
        }
        Op::PtyResize { tid, rows, cols } => {
            let key = skey(inner, guest, &tid);
            if let Some(p) = inner.sess.lock().unwrap().get(&key).and_then(|s| s.pty.as_ref()) { let _ = p.resize(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }); }
            json!(true)
        }
        Op::Stop { sid } => {
            let key = skey(inner, guest, &sid);
            if key == sid { may_drive_sess(inner, guest, &sid)?; let (i, g, t) = (inner.clone(), guest.to_string(), sid.clone()); std::thread::spawn(move || super::serverpeople::log(&i, &g, "session-stopped", &t)); }
            // (not told to the device that asked: it knows, and may be starting it again already)
            end_session(inner, &key, &sid, Some(no));
            json!(true)
        }
        Op::Attach { sid, after, epoch } => {
            let key = skey(inner, guest, &sid);
            let mut m = inner.sess.lock().unwrap();
            let s = m.get_mut(&key).ok_or("gone")?;
            // Claude was started again since the device saw it: it starts over from 0 with this one (and reads the
            // transcript again); nothing is sent now
            if after != super::proto::JOIN && epoch.is_some_and(|e| e != 0 && e != s.epoch) { return Ok(json!({ "restarted": true, "epoch": s.epoch })) }
            // this device's own messages are not sent back to it
            let mine = format!("{{\"type\":\"tern_echo\",\"by\":{}", serde_json::to_string(guest).unwrap_or_default());
            let own = |ev: &SessEv| matches!(ev, SessEv::Line(l) if l.starts_with(&mine));
            if after == super::proto::JOIN {
                // joining (its history comes from Claude's transcript): the message being written, and the questions
                // still waiting for an answer (Tern's own questions only while they wait)
                let open_asks: Vec<u64> = ASKS.lock().unwrap().as_ref().map(|a| a.keys().copied().collect()).unwrap_or_default();
                let stale_ask = |ev: &SessEv| matches!(ev, SessEv::Line(l) if l.starts_with("{\"type\":\"tern_ask\"") && serde_json::from_str::<serde_json::Value>(l).ok().and_then(|j| j["n"].as_u64()).is_none_or(|n| !open_asks.contains(&n)));
                let waiting: Vec<u64> = s.waiting.iter().map(|w| w.1).collect();
                // a question answered already (by another device, or here) is not asked again
                let answered = |q: &u64, e: &SessEv| !waiting.contains(q) && matches!(e, SessEv::Line(l) if l.contains("\"control_request\""));
                for (seq, ev) in s.log.iter().filter(|(q, e)| (*q > s.mark || waiting.contains(q)) && !own(e) && !stale_ask(e) && !answered(q, e) && !matches!(e, SessEv::Line(l) if l.starts_with("{\"type\":\"tern_echo\""))) { let _ = tx.send(Msg::Ev { sid: sid.clone(), seq: *seq, ev: ev.clone() }); }
                add_sink(s, no, tx);
                // where it starts: the device reads the transcript again if more whole messages came since it read it
                return Ok(json!({ "next": s.next, "rev": s.rev, "epoch": s.epoch }))
            } else {
                // Claude was started again since the device last saw it (the numbers began again): all of the new
                // process's output, and the device reads the transcript again
                let after = if after > s.next && key == sid { let _ = tx.send(Msg::Ev { sid: sid.clone(), seq: 1, ev: SessEv::Line(r#"{"type":"tern","what":"gap"}"#.into()) }); 0 } else { after };
                // some output was dropped (the log is limited): the device is told, and reads the transcript again
                if s.log.front().is_some_and(|(q, _)| *q > after + 1) && key == sid { let _ = tx.send(Msg::Ev { sid: sid.clone(), seq: after + 1, ev: SessEv::Line(r#"{"type":"tern","what":"gap"}"#.into()) }); }
                for (seq, ev) in s.log.iter().filter(|(q, e)| *q > after && !own(e)) { let _ = tx.send(Msg::Ev { sid: sid.clone(), seq: *seq, ev: ev.clone() }); }
            }
            add_sink(s, no, tx);
            if epoch.is_some() { json!({ "next": s.next, "epoch": s.epoch }) } else { json!(s.next) }
        }
    })
}

// ---------------------------------------------------------------- Tern's tools of a session started from the other Mac
type Sink = Arc<dyn Fn(SessEv) + Send + Sync>;
static SINKS: Mutex<Option<HashMap<String, (u32, Sink, std::sync::Weak<Inner>)>>> = Mutex::new(None);
static ASKS: Mutex<Option<HashMap<u64, oneshot::Sender<Result<String, String>>>>> = Mutex::new(None);
static ASK_NEXT: AtomicU64 = AtomicU64::new(1);
/// The first word of a line that is a question for the window of the Mac that started the session (never Claude output).
pub const ASK_TYPE: &str = "\"tern_ask\"";
/// A session Claude runs in here for another Mac.
pub fn hosted(sid: &str) -> bool { !sid.is_empty() && SINKS.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(sid)) }
/// Ask the window of the Mac that started the session `sid` (its web panel, terminals, editor): the question goes with
/// the session's output, the answer comes back as the call "tool_reply".
pub async fn ask_guest(sid: &str, tool: &str, args: &serde_json::Value, secs: u64) -> Result<String, String> {
    let (sink, inner) = SINKS.lock().unwrap().as_ref().and_then(|m| m.get(sid).map(|x| (x.1.clone(), x.2.clone()))).ok_or("This session is not connected to a Tern window")?;
    // the team of a project on this machine lives here: its tools are answered here, window or not
    if let Some(i) = inner.upgrade() {
        if let Some(r) = super::serverteam::tool(&i, sid, tool, args).await { return r }
    }
    let n = ASK_NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    ASKS.lock().unwrap().get_or_insert_with(HashMap::new).insert(n, tx);
    let line = serde_json::json!({"type": "tern_ask", "n": n, "tool": tool, "args": args}).to_string();
    // no device shows the session (the laptop is closed, Tern is quit): this machine answers what it can itself
    if let Some(inner) = inner.upgrade() {
        let (watched, cwd) = { let m = inner.sess.lock().unwrap(); m.get(sid).map(|s| (!s.sinks.is_empty(), s.cwd.clone())).unwrap_or((false, String::new())) };
        if !watched { ASKS.lock().unwrap().as_mut().map(|a| a.remove(&n)); return no_window(&inner, &cwd, tool, args).await }
    }
    let mut asked: Option<u64> = None;
    match inner.upgrade() {
        // one window acts on it (the device that wrote into the session last, else the newest): a command runs once
        Some(inner) => {
            let mut m = inner.sess.lock().unwrap();
            let Some(s) = m.get_mut(sid) else { ASKS.lock().unwrap().as_mut().map(|a| a.remove(&n)); return Err("This session is not connected to a Tern window".into()) };
            let pick = s.last_writer.filter(|w| s.sinks.iter().any(|(n, _)| n == w)).or_else(|| s.sinks.last().map(|x| x.0));
            let Some(to) = pick else { ASKS.lock().unwrap().as_mut().map(|a| a.remove(&n)); return Err("No Tern window shows this session now (the user's laptop is closed or Tern is quit).".into()) };
            // not kept for later: a question goes to one window, once
            s.next += 1; let seq = s.next;
            // that window, else (its connection is gone) the next one, newest first
            let mut order: Vec<u64> = vec![to]; order.extend(s.sinks.iter().rev().map(|x| x.0).filter(|x| *x != to));
            let sent = order.iter().find(|o| s.sinks.iter().find(|(x, _)| x == *o).is_some_and(|(_, t)| t.send(Msg::Ev { sid: sid.to_string(), seq, ev: SessEv::Line(line.clone()) }).is_ok())).copied();
            asked = sent;
            if sent.is_none() { ASKS.lock().unwrap().as_mut().map(|a| a.remove(&n)); return Err("No Tern window shows this session now (the user's laptop is closed or Tern is quit).".into()) }
        }
        None => sink(SessEv::Line(line)),
    }
    // the window asked goes away before it answers (the lid closed): with no other window, this machine does it
    let gone = { let (inner, sid) = (inner.clone(), sid.to_string()); async move {
        let Some(to) = asked else { return std::future::pending::<()>().await };
        loop { tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let Some(i) = inner.upgrade() else { return std::future::pending::<()>().await };
            if !i.sess.lock().unwrap().get(&sid).is_some_and(|s| s.sinks.iter().any(|(x, _)| *x == to)) { return } }
    } };
    tokio::select! {
        r = tokio::time::timeout(std::time::Duration::from_secs(secs), rx) => match r {
            Ok(Ok(r)) => r,
            _ => { ASKS.lock().unwrap().as_mut().map(|m| m.remove(&n)); Err("No Tern window showing this session answered (is one open and connected?)".into()) }
        },
        _ = gone => {
            ASKS.lock().unwrap().as_mut().map(|m| m.remove(&n));
            match inner.upgrade() {
                Some(i) => { let (watched, cwd) = { let m = i.sess.lock().unwrap(); m.get(sid).map(|s| (!s.sinks.is_empty(), s.cwd.clone())).unwrap_or((false, String::new())) };
                    // the window may have started it already (a command, a move): only what changes nothing is done again
                    let safe = ["tern_help", "tern_tasks", "tern_terminal", "tern_sessions"].contains(&tool);
                    if watched { Err("The Tern window that was asked went away; ask again".into()) }
                    else if !safe { Err(format!("The Tern window that was doing {tool} went away (the laptop closed) before it answered: it may have started it (in that window's own terminal tab, which keeps running on this machine; Bash `ps` shows it). Ask again only if nothing ran.")) }
                    else { no_window(&i, &cwd, tool, args).await } }
                None => Err("The Tern window that was asked went away".into()),
            }
        }
    }
}
fn tool_reply(a: &serde_json::Value) {
    let n = a["n"].as_u64().unwrap_or(0);
    let r = match a["err"].as_str() { Some(e) => Err(e.to_string()), None => Ok(a["ok"].as_str().unwrap_or("").to_string()) };
    if let Some(tx) = ASKS.lock().unwrap().as_mut().and_then(|m| m.remove(&n)) { let _ = tx.send(r); }
}

// ---------------------------------------------------------------- whose Claude account a session uses (0.6.5)
/// End a session's Claude (or a terminal): every device showing it hears that it ended; it starts again, resuming, at
/// the next message.
pub(crate) fn end_session(inner: &Arc<Inner>, key: &str, sid: &str, skip: Option<u64>) {
    // (0.17.1) which task this ends: read now, before the session's next one can start (Go on, a message right after)
    let task = if key == sid { super::serverteam::working_task(inner, sid) } else { None };
    // a tab this machine opened, closed on a device: gone for every device
    if let Some(t) = key.strip_prefix("srv/") { inner.tabs.lock().unwrap().retain(|x| x.tid != t); }
    if let Some(mut s) = inner.sess.lock().unwrap().remove(key) { s.stdin.take();
        if !s.done { let seq = s.next + 1; fan_out(&mut s, sid, seq, &SessEv::Exited(-1), skip); }
        if !s.done { if s.pty.is_some() { end_terminal(&mut s); } else { unsafe { libc::kill(s.pid as i32, libc::SIGTERM); } } } }
    // a Claude a device ended (Stop, a restart, a rewind, a new account): its task ends as stopped
    if let Some(t) = task { let (i, s2) = (inner.clone(), sid.to_string()); std::thread::spawn(move || { #[cfg(test)] std::thread::sleep(std::time::Duration::from_millis(super::serverruns::STOP_GAP.load(std::sync::atomic::Ordering::Relaxed))); super::serverteam::session_stopped(&i, &s2, &t) }); }
}
/// This device's sessions whose Claude runs now on another account than the one it would start with: (sid, title).
/// (0.10.0) Each against its own project's account: one on the project's own key is not stale (it was restarted after
/// every key change, interrupting its turn).
pub(crate) fn stale_sessions(inner: &Inner, device: &str) -> Vec<(String, String)> {
    let reg = reg_load(&inner.dir);
    let running: Vec<RegEntry> = { let m = inner.sess.lock().unwrap(); reg.into_iter().filter(|e| e.by_id == device && !e.account.is_empty() && m.get(&e.sid).is_some_and(|s| !s.done && s.pty.is_none())).collect() };
    running.into_iter().filter(|e| match cred_for_project(inner, device, &proj_of(e)) { Ok(c) => c.said() != e.account, Err(_) => false }).map(|e| (e.sid, if e.title.is_empty() { "a session".into() } else { e.title })).collect()
}
/// A session's project here (a worktree session runs in another folder).
fn proj_of(e: &RegEntry) -> String { if e.project.is_empty() { e.cwd.clone() } else { e.project.clone() } }
/// (0.15.0) This machine's book of plan windows (`core::usage`), in its own folder.
fn plan_book(inner: &Inner) -> PathBuf { inner.dir.join("plan-limits.json") }
/// The credential Claude starts with: a device's own API key, the company key, or the machine's own login (only for
/// its owner's devices: one person's subscription is not shared).
#[derive(Clone)]
pub(crate) enum Cred { Key(String, String), Login }
impl Cred { /** whose account, as said to people (the session list's "account") */ fn said(&self) -> String { match self { Cred::Key(_, who) => who.clone(), Cred::Login => "the server's login".to_string() } } }
pub const COMPANY_KEY: &str = "tern-server-company-claude-key";
pub fn company_key() -> Option<String> { crate::core::db::keychain::get(COMPANY_KEY).filter(|k| !k.trim().is_empty()) }
/// (0.10.0) A device's own choice of Claude account for one of its projects on this machine (Tern's "Claude
/// account…" of a remote project): a key or token with its name, or this machine's own sign-in. Kept here so what the
/// machine starts by itself for that project (automations, team tasks, a session after a restart) uses it, with no
/// device connected. Saved in agents/project-accounts.json (0600): the key itself only when the person keeps their key
/// on this machine (else only its name, and a start says it waits for the device rather than using another account).
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub(crate) struct ProjAcct { #[serde(default, skip_serializing_if = "String::is_empty")] pub key: String, #[serde(default)] pub label: String, #[serde(default)] pub own: bool, #[serde(default)] pub keep: bool }
fn proj_accts_path(inner: &Inner) -> PathBuf { inner.dir.join("agents").join("project-accounts.json") }
pub(crate) fn load_proj_accts(inner: &Inner) {
    let v: HashMap<String, HashMap<String, ProjAcct>> = std::fs::read(proj_accts_path(inner)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    *inner.proj_accts.lock().unwrap() = v;
}
pub(crate) fn save_proj_accts(inner: &Inner) {
    let v: HashMap<String, HashMap<String, ProjAcct>> = inner.proj_accts.lock().unwrap().iter().map(|(d, m)| (d.clone(), m.iter().map(|(r, a)| (r.clone(), ProjAcct { key: if a.keep { a.key.clone() } else { String::new() }, ..a.clone() })).collect())).collect();
    super::auth::write_private(&proj_accts_path(inner), &serde_json::to_string(&v).unwrap_or_default());
}
/// Set (or clear) a device's choice for one project; `keep` comes from what the device said before.
fn set_proj_acct(inner: &Inner, device: &str, root: &str, choice: Option<ProjAcct>) {
    if device.is_empty() || root.is_empty() { return }
    let root = root.trim_end_matches('/').to_string();
    let changed = { let mut g = inner.proj_accts.lock().unwrap(); let m = g.entry(device.to_string()).or_default();
        // kept on this machine when the person keeps their key here (Settings → Remote access)
        let keep = m.values().any(|a| a.keep) || std::fs::read(kept_keys_path(inner)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| v[device].is_object());
        match choice { Some(c) => { let c = ProjAcct { keep: c.keep || keep, ..c }; let was = m.insert(root, c.clone()); was.as_ref() != Some(&c) } None => m.remove(&root).is_some() } };
    if changed { save_proj_accts(inner); }
}
/// (0.10.0) `my_projects`: every project choice of a device at once (it sends them when they change and when it
/// connects): root → {key, label} or {own: true}; a project left out follows the machine's choice for the device.
fn set_proj_accts(inner: &Inner, device: &str, list: &serde_json::Value, keep: bool) {
    if device.is_empty() { return }
    let mut m: HashMap<String, ProjAcct> = HashMap::new();
    if let Some(o) = list.as_object() { for (r, x) in o.iter().take(2000) {
        let r = r.trim_end_matches('/'); if !r.starts_with('/') || r.split('/').any(|c| c == "..") { continue }
        let key = x["key"].as_str().unwrap_or("").trim().to_string(); let own = x["own"] == true;
        if key.is_empty() && !own { continue }
        let label: String = x["label"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(40).collect();
        m.insert(r.to_string(), ProjAcct { key, label, own, keep });
    } }
    let changed = { let mut g = inner.proj_accts.lock().unwrap(); let was = g.insert(device.to_string(), m.clone()); was.unwrap_or_default() != m };
    if changed { save_proj_accts(inner); }
}
/// The account a device's Claude starts with in a folder here: its own choice for the project that holds it (the
/// longest root; a worktree is in its project), else the machine's choice for the device. A key not kept here that
/// the machine forgot (it restarted): why, never another account.
pub(crate) fn cred_for_project(inner: &Inner, device: &str, dir: &str) -> Result<Cred, String> {
    let find = |d: &str| { let g = inner.proj_accts.lock().unwrap(); let d = d.trim_end_matches('/');
        g.get(device)?.iter().filter(|(r, _)| d == r.as_str() || d.starts_with(&format!("{r}/"))).max_by_key(|(r, _)| r.len()).map(|(_, a)| a.clone()) };
    let Some(a) = find(dir).or_else(|| super::wt::main_root(dir).and_then(|r| find(&r))) else { return cred_for(inner, device) };
    if a.own {
        let c = inner.cfg.lock().unwrap();
        return if !c.server || c.is_owner(device) { Ok(Cred::Login) } else { Err("This machine's own Claude sign-in is its owner's: choose one of your keys or tokens for this project".into()) }
    }
    let name = inner.cfg.lock().unwrap().trusted.iter().find(|t| t.id == device).map(|t| t.name.clone()).unwrap_or_default();
    if a.key.is_empty() { return Err(format!("This project's Claude account \"{}\" is sent by {}'s Tern, and this machine restarted since: it starts when that Tern connects (or keep your key on this machine). It does not start on another account by itself.", a.label, if name.is_empty() { "the person" } else { &name })) }
    Ok(Cred::Key(a.key, format!("{name}'s key ({})", a.label)))
}
fn cred_for(inner: &Inner, device: &str) -> Result<Cred, String> {
    let name = inner.cfg.lock().unwrap().trusted.iter().find(|t| t.id == device).map(|t| t.name.clone()).unwrap_or_default();
    if let Some(k) = inner.keys.lock().unwrap().get(device).cloned() {
        let label = inner.key_names.lock().unwrap().get(device).cloned().unwrap_or_default();
        return Ok(Cred::Key(k, if label.is_empty() { format!("{name}'s key") } else { format!("{name}'s key ({label})") }))
    }
    if let Some(k) = company_key() { return Ok(Cred::Key(k, "the company key".into())) }
    let cfg = inner.cfg.lock().unwrap();
    if device.is_empty() || !cfg.server || cfg.is_owner(device) { return Ok(Cred::Login) }
    Err("This server's Claude login is its owner's (one person's account is not shared). Choose one of your Claude keys or tokens for this machine in Tern (Settings → My machines), or ask the owner for a company key (tern-server key set).".into())
}
/// Claude's environment for that credential: exactly one, and none of them for the commands Claude runs.
fn cred_env(cmd: &mut std::process::Command, c: &Cred) {
    match c {
        // a person's key or the company key: the only credential, and the commands Claude runs never see it
        // (0.9.9) an API key, or a subscription token from `claude setup-token`: each as what it is
        Cred::Key(k, _) => { let (set, gone) = crate::core::claude_keys::env_for(k); for g in gone { cmd.env_remove(g); } cmd.envs(set); }
        // the machine's own login, however it is signed in (its sign-in, or a token or key in its environment)
        Cred::Login => {}
    }
}
/// (0.10.0) What a Claude started here for `proj` gets from the window's own choices: only in This Mac's engine (it
/// works for that Mac's window), only on the Mac's own sign-in (a device's key stays that device's), and never on
/// another machine for a device (a device's sessions there use that machine's own network, as its chats do).
#[cfg(test)] thread_local! { pub(crate) static ENGINE_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
fn in_engine() -> bool {
    #[cfg(test)] if ENGINE_TEST.with(|c| c.get()) { return true }
    super::localengine::is_engine_process()
}
#[allow(clippy::type_complexity)]
pub(crate) fn local_choices(cred: &Cred, proj: &str) -> Result<(Vec<(String, String)>, Vec<(String, String)>, Vec<&'static str>), String> {
    if !in_engine() || !matches!(cred, Cred::Login) || proj.is_empty() { return Ok((vec![], vec![], vec![])) }
    let net = crate::core::netvia::claude_env(proj)?.unwrap_or_default();
    let (acct, gone) = crate::core::accounts::session_env(proj)?;
    Ok((net, acct, gone))
}
/// Whether a session runs (or would start) on the machine's own Claude login: its owner's account.
pub(crate) fn uses_owner_login(inner: &Inner, sid: &str) -> bool {
    if !inner.cfg.lock().unwrap().server { return false }
    let Some(e) = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid) else { return false };
    if !e.account.is_empty() && inner.sess.lock().unwrap().get(sid).is_some_and(|s| !s.done) { return e.account == "the server's login" }
    matches!(cred_for_project(inner, &e.by_id, &proj_of(&e)), Ok(Cred::Login))
}
/// A one-off Claude call's account (an automation's): the environment to set, and whether to take out the rest.
/// (0.10.0) For its project (`root`): the device's own choice for it, as its sessions get.
pub(crate) fn cred_pairs(inner: &Inner, device: &str, root: &str) -> Result<(Vec<(String, String)>, bool), String> {
    match cred_for_project(inner, device, root)? { Cred::Key(k, _) => Ok((crate::core::claude_keys::env_for(&k).0, true)), Cred::Login => Ok((vec![], false)) }
}
/// A command in a terminal tab of this machine (an automation's Run task step): its title.
pub(crate) fn run_tab(inner: &Arc<Inner>, root: &str, title: &str, cmd: &str) -> Result<String, String> { srv_run(inner, root, title, cmd).map(|t| t.title) }
pub(crate) fn is_owner(inner: &Inner, device: &str) -> bool { let c = inner.cfg.lock().unwrap(); !c.server || c.is_owner(device) }
/// (0.11.0) The person a device belongs to (its name when it has no person; "" the machine itself).
pub(crate) fn person_of(inner: &Inner, device: &str) -> String { inner.cfg.lock().unwrap().person_of(device) }
/// (0.11.0) A viewer on a Tern Server: opens, reads and watches; changes nothing.
pub(crate) fn is_viewer(inner: &Inner, device: &str) -> bool { let c = inner.cfg.lock().unwrap(); c.server && c.is_viewer(device) }
pub const VIEWER_NO: &str = "You can open and watch here (viewer). Ask the server's owner to make you a member to change things.";
/// (0.11.0) What a viewer may ask: reading files, git state, sessions and their conversations.
fn viewer_may(op: &Op) -> bool {
    match op {
        Op::Ping | Op::ListDir { .. } | Op::Read { .. } | Op::GitStatus { .. } | Op::GitBranch { .. } | Op::GitShowHead { .. } | Op::Patch { .. } | Op::Attach { .. } => true,
        Op::Call { f, .. } => ["sessions", "conversation", "machine", "my_zone", "usage", "team_state", "history", "transcript", "files", "index", "open_target", "search_text", "outline", "health", "claude_info", "fs_changes", "proc_rss", "auto2_list", "agents_list", "srv_tabs", "tools", "team", "my_account", "big"].contains(&f.as_str()),
        _ => false,
    }
}
/// (0.11.0) Whether a device may change an automation made by `maker`: the same person, or the owner (and anyone on a
/// Mac's own host, as before).
pub(crate) fn may_change_auto(inner: &Inner, device: &str, maker: &str) -> bool {
    let c = inner.cfg.lock().unwrap();
    !c.server || maker.is_empty() || c.is_owner(device) || (!c.is_viewer(device) && c.same_person(device, maker))
}
/// (0.11.0) Whether a device may type into, stop, rename or close a session: the person who started it, the server's
/// owner, or anyone when its person turned on "Let others type". Watching needs nothing.
pub(crate) fn may_drive_sess(inner: &Inner, device: &str, sid: &str) -> Result<(), String> {
    let c = inner.cfg.lock().unwrap();
    if !c.server { return Ok(()) }
    if c.is_viewer(device) { return Err(VIEWER_NO.into()) }
    if c.is_owner(device) { return Ok(()) }
    let Some(e) = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid) else { return Ok(()) };
    if e.by_id.is_empty() || e.shared || c.same_person(device, &e.by_id) { return Ok(()) }
    let who = { let p = c.person_of(&e.by_id); if p.is_empty() { e.by.clone() } else { p } };
    Err(format!("not-yours:{who}'s session: you can watch it. Ask to join, or fork it to go on with it on your own account."))
}
/// (0.11.0) Database changes waiting for Commit on a shared connection belong to who made them (connection → device).
static TX_BY: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// Another person's changes wait on this connection: until they commit or roll back, only they (or the owner) run
/// statements, commit, roll back, cancel or disconnect it (anything else would go into their transaction or drop it).
pub(crate) fn db_tx_guard(inner: &Inner, guest: &str, conn: &str, op: &str) -> Result<(), String> {
    let by = TX_BY.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(conn).cloned());
    let Some(d) = by else { return Ok(()) };
    if is_owner(inner, guest) || inner.cfg.lock().unwrap().same_person(guest, &d) { return Ok(()) }
    if matches!(op, "Commit" | "Run" | "ClaudeRun" | "Cancel" | "Disconnect") { return Err(format!("{}'s changes wait for Commit on this connection: only they (or the owner) change, commit or roll them back until then", person_of(inner, &d))) }
    Ok(())
}
/// After a database request: whose waiting changes they are (said to everyone else in the answer).
pub(crate) fn db_tx_after(inner: &Inner, guest: &str, conn: &str, op: &str, v: &mut serde_json::Value) {
    let mut g = TX_BY.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_with(HashMap::new);
    match op { "Run" | "ClaudeRun" => { m.entry(conn.to_string()).or_insert_with(|| guest.to_string()); } "Commit" | "Disconnect" => { m.remove(conn); } _ => {} }
    if v["tx"]["pending"].as_u64() == Some(0) { m.remove(conn); }
    if let (Some(d), true) = (m.get(conn).cloned(), v.is_object()) { if !inner.cfg.lock().unwrap().same_person(guest, &d) { v["by"] = person_of(inner, &d).into(); } }
}
/// (0.11.0) "Ask to join": who asked to type in a session (sid → people), until its person answers.
static JOIN_ASKS: Mutex<Option<HashMap<String, Vec<String>>>> = Mutex::new(None);
fn join_asks(sid: &str) -> Vec<String> { JOIN_ASKS.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(sid).cloned()).unwrap_or_default() }
/// (0.11.0) A person's spending this month on the company key (US cents).
pub(crate) fn company_spend_cents(inner: &Inner, person: &str) -> u64 {
    let v: serde_json::Value = std::fs::read_to_string(inner.dir.join("usage.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::json!({}));
    let c = inner.cfg.lock().unwrap();
    v[chrono_month()].as_object().map(|o| o.iter().filter(|(k, e)| e["account"] == "the company key" && { let d = k.split('|').next().unwrap_or(""); c.person_of(d) == person }).map(|(_, e)| e["cost"].as_f64().unwrap_or(0.0)).sum::<f64>()).map(|d| (d * 100.0).round() as u64).unwrap_or(0)
}
/// Whether a device is still let in here.
/// The TCP port webhooks come in on (a Tern Server's setting; 47491).
pub(crate) fn hook_port(_inner: &Inner) -> u16 { crate::core::server::hook_port() }
pub(crate) fn is_trusted(inner: &Inner, device: &str) -> bool { inner.cfg.lock().unwrap().trusted.iter().any(|t| t.id == device) }
/// An owner's device that is let in (the most recently seen), for an owner's automation whose device was removed.
pub(crate) fn owner_device(inner: &Inner) -> Option<String> { inner.cfg.lock().unwrap().trusted.iter().filter(|t| t.role != "member").max_by_key(|t| t.last_ms).map(|t| t.id.clone()) }
/// A device's time zone (it says it when it connects): where "every day at 09:00" means 09:00 for that person.
pub(crate) fn zone_of(inner: &Inner, device: &str) -> Option<String> {
    let v: serde_json::Value = std::fs::read_to_string(inner.dir.join("zones.json")).ok().and_then(|t| serde_json::from_str(&t).ok())?;
    v[device].as_str().filter(|z| !z.is_empty()).map(str::to_string)
}
fn set_zone(inner: &Inner, device: &str, tz: &str) {
    if device.is_empty() || tz.len() > 64 || jiff::tz::TimeZone::get(tz).is_err() { return }
    static ZL: Mutex<()> = Mutex::new(());
    let _g = ZL.lock().unwrap_or_else(|e| e.into_inner());
    let p = inner.dir.join("zones.json");
    let mut v: serde_json::Value = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::json!({}));
    if v[device].as_str() == Some(tz) { return }
    v[device] = tz.into(); let _ = std::fs::write(&p, v.to_string());
}
/// A session the owner's side started (an owner's device, or the machine itself).
pub(crate) fn session_of_owner(inner: &Inner, sid: &str) -> bool { reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).is_none_or(|e| e.by_id.is_empty() || is_owner(inner, &e.by_id)) }
/// Whether the machine can start this session's Claude now (a member's key arrives when their device connects).
/// A session an automation uses works on that automation's account: an owner's session made on a device that was
/// removed since goes on with the owner device the automation now acts for (B4).
pub(crate) fn reg_take_over(inner: &Inner, sid: &str, by: &str) {
    if by.is_empty() { return }
    let Some(e) = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid) else { return };
    if e.by_id == by || (is_trusted(inner, &e.by_id) && !e.by_id.is_empty()) { return }
    reg_touch(inner, sid, |e| e.by_id = by.to_string());
}
pub(crate) fn can_start(inner: &Inner, sid: &str) -> Result<(), String> { match reg_load(&inner.dir).into_iter().find(|e| e.sid == sid) { Some(e) => cred_for_project(inner, &e.by_id, &proj_of(&e)).map(|_| ()), None => cred_for(inner, "").map(|_| ()) } }
/// Interrupt a session's turn (as Esc does).
pub(crate) fn interrupt(inner: &Inner, sid: &str) {
    let line = serde_json::json!({"type": "control_request", "request_id": format!("tern-int-{}", now_ms()), "request": {"subtype": "interrupt"}}).to_string();
    if let Some(s) = inner.sess.lock().unwrap().get(sid).filter(|s| !s.done) { if let Some(w) = s.stdin.as_ref() { let mut b = line.into_bytes(); b.push(b'\n'); let _ = w.send(b); } }
}
/// A new session in the machine's list (not started: its first task or message starts it).
pub(crate) fn reg_add(inner: &Inner, e: RegEntry) { reg_edit(inner, |v| v.push(e)); }
/// Answer what a session waits on, as a device would (a permission, a plan, a question): tern_answer.
pub(crate) fn answer_waiting(inner: &Inner, sid: &str, allow: bool, answers: &serde_json::Value, feedback: Option<&str>) -> Result<String, String> {
    use crate::core::claude::{Msg as M, PermState, AskState, PlanState};
    let mut m = inner.sess.lock().unwrap();
    let s = m.get_mut(sid).filter(|s| !s.done).ok_or("That session is not running")?;
    // only a question that still waits (one a device or an Auto rule answered is not answered again)
    let open: Vec<String> = s.waiting.iter().map(|w| w.0.clone()).collect();
    let card = s.convo.as_ref().and_then(|c| c.msgs.iter().rev().find(|x| match x { M::Perm { id, state: PermState::Pending, .. } | M::Ask { id, state: AskState::Pending, .. } | M::Plan { id, state: PlanState::Pending, .. } => open.contains(id), _ => false }).cloned()).ok_or("Nothing is waiting in that session")?;
    let (rid, resp, what) = match &card {
        M::Perm { id, input, .. } => (id.clone(), if allow { serde_json::json!({"behavior": "allow", "updatedInput": input}) } else { serde_json::json!({"behavior": "deny", "message": feedback.unwrap_or("Denied")}) }, if allow { "Allowed" } else { "Denied" }),
        M::Plan { id, plan, .. } => (id.clone(), if allow { serde_json::json!({"behavior": "allow", "updatedInput": {"plan": plan}}) } else { serde_json::json!({"behavior": "deny", "message": feedback.unwrap_or("Keep planning.")}) }, if allow { "Approved the plan" } else { "Sent the plan back" }),
        M::Ask { id, input, .. } => { if !answers.is_object() { return Err("Give answers: {\"<question>\": \"<option label or text>\"}".into()) } let mut i = input.clone(); i["answers"] = answers.clone(); (id.clone(), serde_json::json!({"behavior": "allow", "updatedInput": i}), "Answered") }
        _ => unreachable!(),
    };
    let line = serde_json::json!({"type": "control_response", "response": {"subtype": "success", "request_id": rid, "response": resp}}).to_string();
    let mut b = line.clone().into_bytes(); b.push(b'\n');
    s.stdin.as_ref().ok_or("not-running")?.send(b).map_err(|_| "not-running".to_string())?;
    s.waiting.retain(|(r, _)| *r != rid);
    if let Some(c) = s.convo.as_mut() { c.msgs.each_mut(|m| m.is_card(&rid), |x| match x { M::Perm { state, .. } => *state = if allow { PermState::Allowed } else { PermState::Denied }, M::Plan { state, .. } => *state = if allow { PlanState::Approved } else { PlanState::Rejected }, M::Ask { state, .. } => *state = AskState::Answered, _ => {} }); }
    if let Some(e) = super::proto::echo_line("this machine", &line) { s.next += 1; let seq = s.next; let ev = SessEv::Line(e); fan_out(s, sid, seq, &ev, None); keep(s, seq, ev); }
    Ok(what.into())
}
/// Usage per person: what each device's sessions cost (Claude Code's own estimate, per turn).
fn add_usage(inner: &Inner, device: &str, account: &str, cost: f64) {
    if cost <= 0.0 { return }
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    let p = inner.dir.join("usage.json");
    let mut v: serde_json::Value = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(serde_json::json!({}));
    let name = inner.cfg.lock().unwrap().trusted.iter().find(|t| t.id == device).map(|t| t.name.clone()).unwrap_or(if device.is_empty() { "this machine".into() } else { device.chars().take(10).collect() });
    let month = chrono_month();
    // one row per person and account (the same person on their own key and on the company key are two rows)
    let e = &mut v[month][format!("{}|{account}", if device.is_empty() { "machine" } else { device })];
    e["name"] = name.into(); e["account"] = account.into();
    e["cost"] = (((e["cost"].as_f64().unwrap_or(0.0) + cost) * 10_000.0).round() / 10_000.0).into(); e["turns"] = (e["turns"].as_u64().unwrap_or(0) + 1).into();
    super::auth::write_private(&p, &v.to_string());
}
fn chrono_month() -> String { let d = now_ms() / 86_400_000; let (y, m, _) = civil(d as i64); format!("{y:04}-{m:02}") }
/// Days since 1970 → (year, month, day) (Howard Hinnant's algorithm).
fn civil(z: i64) -> (i64, u32, u32) { let z = z + 719468; let era = z.div_euclid(146097); let doe = z - era * 146097; let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365; let y = yoe + era * 400; let doy = doe - (365 * yoe + yoe / 4 - yoe / 100); let mp = (5 * doy + 2) / 153; let d = (doy - (153 * mp + 2) / 5 + 1) as u32; let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32; (if m <= 2 { y + 1 } else { y }, m, d) }

// ---------------------------------------------------------------- the machine starts and writes to its sessions (0.6.5)
/// (0.17.0) The mode a session the machine starts itself has: its own, else this machine's Claude Code settings' (never
/// skipping permissions nobody chose for it; a run or an automation without one asks).
fn machine_mode(e: &RegEntry) -> String {
    if !e.mode.is_empty() || matches!(e.role.as_str(), "run" | "review" | "automation") { return e.mode.clone() }
    Some(crate::core::claude_update::start_mode()).filter(|m| m != "bypassPermissions").unwrap_or_default()
}
/// Start a session's Claude here from what the machine's list knows of it (its folder, mode, model, effort, Claude's
/// own id to resume): no device needed. Its output is kept for the devices that come.
pub(crate) fn start_session(inner: &Arc<Inner>, sid: &str) -> Result<(), String> {
    let _one = START_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if inner.sess.lock().unwrap().get(sid).is_some_and(|s| !s.done) { return Ok(()) }
    let e = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).ok_or("No such session on this machine")?;
    let o = crate::core::engine::StartOpts { db_tools: false, cwd: e.cwd.clone(), resume: Some(e.claude_id.clone()).filter(|c| !c.is_empty()), mode: machine_mode(&e),
        model: Some(e.model.clone()).filter(|m| !m.is_empty()), effort: Some(e.effort.clone()).filter(|x| !x.is_empty()), sid: sid.to_string(), ..Default::default() };
    let mut args = crate::core::engine::live_args(&o);
    // (0.8.x) a run's session (and its reviewer) works on outside text: no switch to skip permissions, none of Tern's
    // own tools (they can commit, read other sessions, open terminals); only what its automation gives it
    let run = e.role == "run" || e.role == "review";
    if run { args.retain(|a| a != "--allow-dangerously-skip-permissions"); } else { args.extend(crate::core::db::mcp::session_args(&own_exe(), false, sid)); }
    args.extend(e.extra.iter().cloned());
    // the browser on the server also for sessions the machine starts itself (automations, team tasks): no laptop needed
    if crate::core::browser::enabled() && crate::core::browser::installed() { args = crate::core::browser::with_browser(args); }
    let (tx, _) = mpsc::unbounded_channel::<Msg>();
    // (0.9.10) its project's own account when it had one, else the machine's choice for its device; (0.10.0) the choice
    // of the device that started it, kept on this machine (it survives a restart; was in memory only)
    let cred = cred_for_project(inner, &e.by_id, &proj_of(&e))?;
    let account = match &cred { Cred::Key(_, who) => who.clone(), Cred::Login => "the server's login".to_string() };
    spawn_claude(inner, sid, sid, &args, &e.cwd, &e.model, 0, &tx, e.rev, &cred, &proj_of(&e))?;
    reg_touch(inner, sid, |x| x.account = account);
    if let Some(s) = inner.sess.lock().unwrap().get_mut(sid) { s.sinks.clear(); }
    Ok(())
}
/// Write a message into a session as the machine (a task, a report, a fix round): it starts Claude if needed, and
/// every device showing the session sees the message.
pub(crate) fn send_text(inner: &Arc<Inner>, sid: &str, text: &str) -> Result<(), String> {
    start_session(inner, sid)?;
    let line = serde_json::json!({"type": "user", "message": {"role": "user", "content": [{"type": "text", "text": text}]}}).to_string();
    let mut m = inner.sess.lock().unwrap();
    let s = m.get_mut(sid).filter(|s| !s.done).ok_or("not-running")?;
    let mut b = line.clone().into_bytes(); b.push(b'\n');
    s.stdin.as_ref().ok_or("not-running")?.send(b).map_err(|_| "not-running".to_string())?;
    s.busy = true; s.touched.clear();
    if let Some(c) = s.convo.as_mut() { c.msgs.push(crate::core::claude::Msg::User { text: text.to_string(), images: vec![] }); }
    if let Some(e) = super::proto::echo_line("this machine", &line) { s.next += 1; let seq = s.next; let ev = SessEv::Line(e); fan_out(s, sid, seq, &ev, None); keep(s, seq, ev); }
    Ok(())
}
/// A session's state here: (running, busy, waiting for the user).
pub(crate) fn sess_state(inner: &Inner, sid: &str) -> (bool, bool, bool) { inner.sess.lock().unwrap().get(sid).filter(|s| !s.done).map(|s| (true, s.busy, !s.waiting.is_empty())).unwrap_or((false, false, false)) }
/// The answer of its last turn, and the files that turn changed.
pub(crate) fn last_turn(inner: &Inner, sid: &str) -> (String, Vec<String>) { inner.sess.lock().unwrap().get(sid).map(|s| (s.convo.as_ref().map(|c| crate::core::team::last_answer(&c.msgs)).unwrap_or_default(), s.touched.clone())).unwrap_or_default() }
pub(crate) fn dir_of(inner: &Inner) -> &std::path::Path { &inner.dir }
pub(crate) fn my_id(inner: &Inner) -> String { inner.me.clone() }
/// (0.11.0) The settings changed as they are on disk now, and applied (devices no longer let in are disconnected).
pub(crate) fn edit_cfg(inner: &Inner, f: impl FnOnce(&mut HostCfg)) -> HostCfg { let fresh = HostCfg::edit_in(&inner.dir, f); apply_cfg(inner, fresh.clone()); fresh }
pub(crate) fn cfg_now(inner: &Inner) -> HostCfg { inner.cfg.lock().unwrap().clone() }
/// (0.11.0) The machine's sessions started by these devices: (sid, running).
pub(crate) fn sessions_by(inner: &Inner, devices: &[String]) -> Vec<(String, bool)> {
    let m = inner.sess.lock().unwrap();
    reg_load(&inner.dir).into_iter().filter(|e| devices.contains(&e.by_id)).map(|e| { let r = m.get(&e.sid).is_some_and(|s| !s.done); (e.sid, r) }).collect()
}
/// (0.11.0) The machine's running Claude sessions, and whether each is in use now (a turn, a question, or a device
/// showing it).
pub(crate) fn sessions_in_use(inner: &Inner) -> Vec<(String, bool)> {
    let reg: std::collections::HashSet<String> = reg_load(&inner.dir).into_iter().map(|e| e.sid).collect();
    inner.sess.lock().unwrap().iter().filter(|(k, s)| !k.contains('/') && !s.done && s.pty.is_none() && reg.contains(*k)).map(|(k, s)| (k.clone(), s.busy || !s.sinks.is_empty() || !s.waiting.is_empty())).collect()
}
/// (0.11.0) Stop a running session of the machine (every device showing it hears it ended).
pub(crate) fn stop_session(inner: &Arc<Inner>, sid: &str) { end_session(inner, sid, sid, None); }
/// (0.11.0) Sessions of these devices now belong to another device (a person removed gave their work to someone).
pub(crate) fn give_sessions(inner: &Inner, from: &[String], to: &str, to_name: &str) { reg_edit(inner, |v| for e in v.iter_mut().filter(|e| from.contains(&e.by_id)) { e.by_id = to.to_string(); e.by = to_name.to_string(); }); }
/// (0.11.0) Everything this machine keeps for a device that was taken out: its key (memory and kept), its project
/// accounts, its time zone. Its usage history stays.
pub(crate) fn forget_device_data(inner: &Inner, device: &str) {
    inner.keys.lock().unwrap().remove(device);
    inner.key_names.lock().unwrap().remove(device);
    keep_key(inner, device, None);
    if inner.proj_accts.lock().unwrap().remove(device).is_some() { save_proj_accts(inner); }
    let p = inner.dir.join("zones.json");
    if let Some(mut v) = std::fs::read_to_string(&p).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) { if let Some(o) = v.as_object_mut() { if o.remove(device).is_some() { let _ = std::fs::write(&p, v.to_string()); } } }
}
/// (0.11.0) What this machine keeps for a device (said before removing it): a key kept, project accounts.
pub(crate) fn device_data(inner: &Inner, device: &str) -> (bool, usize) {
    let kept = std::fs::read(kept_keys_path(inner)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| v[device].is_object()) || inner.keys.lock().unwrap().contains_key(device);
    (kept, inner.proj_accts.lock().unwrap().get(device).map(|m| m.len()).unwrap_or(0))
}
/// What a session's Claude cost so far (Claude Code's own estimate).
/// Whether a device is connected now.
pub(crate) fn connected(inner: &Inner, device: &str) -> bool { inner.guests.lock().unwrap().values().any(|(_, i, _)| i == device) }
/// (0.8.4) Keys a person chose to keep on this machine (their runs go on after a restart): `agents/keys.json`, 0600.
fn kept_keys_path(inner: &Inner) -> PathBuf { inner.dir.join("agents").join("keys.json") }
pub(crate) fn load_kept_keys(inner: &Inner) {
    let v: serde_json::Value = std::fs::read(kept_keys_path(inner)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if let Some(o) = v.as_object() { for (dev, x) in o { if let Some(k) = x["key"].as_str() { inner.keys.lock().unwrap().insert(dev.clone(), k.to_string()); inner.key_names.lock().unwrap().insert(dev.clone(), x["label"].as_str().unwrap_or("").to_string()); } } }
}
pub(crate) fn keep_key(inner: &Inner, device: &str, key: Option<(&str, &str)>) {
    let p = kept_keys_path(inner);
    let mut v: serde_json::Value = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(serde_json::json!({}));
    match key { Some((k, l)) => { v[device] = serde_json::json!({ "key": k, "label": l }); } None => { if let Some(o) = v.as_object_mut() { o.remove(device); } } }
    if let Some(d) = p.parent() { let _ = std::fs::create_dir_all(d); }
    let _ = std::fs::write(&p, serde_json::to_vec(&v).unwrap_or_default());
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)); }
}
pub(crate) fn sess_cost(inner: &Inner, sid: &str) -> f64 { inner.sess.lock().unwrap().get(sid).and_then(|s| s.convo.as_ref().map(|c| c.cost)).unwrap_or(0.0) }
/// A session works in this folder from now on (a run's reviewer reads where the run's work is).
pub(crate) fn reg_set_cwd(inner: &Inner, sid: &str, cwd: &str) { reg_touch(inner, sid, |e| e.cwd = cwd.to_string()); }
/// A session's extra Claude arguments (set before it starts).
pub(crate) fn reg_set_extra(inner: &Inner, sid: &str, extra: &[String]) { let x = extra.to_vec(); reg_touch(inner, sid, |e| e.extra = x); }
/// Remove a session's own worktree (and its branch), only one Tern made.
pub(crate) fn wt_remove_of(inner: &Inner, sid: &str) -> Result<(), String> {
    let e = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid).ok_or("No such session")?;
    let w = e.wt.ok_or("It has no worktree")?;
    crate::core::files::agents::wt_remove(e.project.clone(), w.path.clone(), w.branch.clone()).map(|_| ())
}
/// The shell commands its last turn ran (Claude's Bash calls after the last message it was sent).
pub(crate) fn turn_commands(inner: &Inner, sid: &str) -> Vec<String> {
    inner.sess.lock().unwrap().get(sid).and_then(|s| s.convo.as_ref()).map(|c| commands_of(c)).unwrap_or_default()
}
/// A turn as it was when it ended: its answer, the files it changed, the shell commands it ran.
#[derive(Clone, Debug, Default)]
pub(crate) struct TurnDone { pub report: String, pub files: Vec<String>, pub cmds: Vec<String> }
fn turn_done(s: &HostSess) -> TurnDone { TurnDone { report: s.convo.as_ref().map(|c| crate::core::team::last_answer(&c.msgs)).unwrap_or_default(), files: s.touched.clone(), cmds: s.convo.as_ref().map(|c| commands_of(c)).unwrap_or_default() } }
fn commands_of(c: &crate::core::session::Convo) -> Vec<String> {
    use crate::core::claude::Msg as M;
    let start = c.msgs.iter().rposition(|x| matches!(x, M::User { .. })).map(|i| i + 1).unwrap_or(0);
    fn walk(v: &crate::core::msgs::Msgs, out: &mut Vec<String>) { for x in v { if let M::Tool(t) = x { if t.name == "Bash" { if let Some(cmd) = t.input.as_ref().and_then(|i| i["command"].as_str()) { out.push(cmd.to_string()); } } walk(&t.kids, out); } } }
    let mut out = vec![]; walk(&c.msgs.since(start), &mut out); out
}
pub(crate) fn notify_ui(inner: &Inner, title: &str, text: &str) { (inner.ui)(HostEv::Notice { title: title.into(), text: text.into() }); }

// ---------------------------------------------------------------- work with no window (0.6.4)
/// A terminal tab this machine opened itself; devices show it when they come (tern_terminal, the Terminal panel).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct SrvTab { pub tid: String, pub title: String, pub cmd: String, pub root: String, pub started: u64 }
const SRV_TABS_MAX: usize = 30;
fn srv_key(tid: &str) -> String { format!("srv/{tid}") }
/// Its state and last lines, as tern_terminal and tern_run give them.
fn srv_tab_state(s: &HostSess) -> String {
    let code = s.log.iter().rev().find_map(|(_, e)| if let SessEv::Exited(c) = e { Some(*c) } else { None });
    match (s.done, code) { (false, _) => "running".to_string(), (true, Some(0)) => "finished (exit 0)".into(), (true, Some(c)) => format!("failed (exit {c})"), (true, None) => "ended".into() }
}
fn srv_tab_text(inner: &Inner, t: &SrvTab, lines: usize) -> String {
    use base64::Engine;
    let m = inner.sess.lock().unwrap();
    let Some(s) = m.get(&srv_key(&t.tid)) else { return format!("tab {} · {} · gone", t.tid, t.title) };
    let state = srv_tab_state(s);
    if lines == 0 { return format!("tab {} · {} · {state}", t.tid, t.title) }
    let mut p = vt100::Parser::new(50, 160, crate::core::termtext::SCROLLBACK);
    for (_, e) in &s.log { if let SessEv::Bytes(b) = e { if let Ok(d) = base64::engine::general_purpose::STANDARD.decode(b) { p.process(&d); } } }
    let tail = crate::core::termtext::tail(&mut p, lines);
    format!("tab {} · {} · {state}\n{}", t.tid, t.title, if tail.trim().is_empty() { "(no output yet)".into() } else { tail })
}
/// Open a terminal tab here that runs `cmd` in `root` (with the JDK and SDK found here, like a build task).
fn srv_run(inner: &Arc<Inner>, root: &str, title: &str, cmd: &str) -> Result<SrvTab, String> {
    // counted and started as one step (many runs at once never pass the limit together)
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
    { let m = inner.sess.lock().unwrap(); let running = inner.tabs.lock().unwrap().iter().filter(|t| m.get(&srv_key(&t.tid)).is_some_and(|s| !s.done)).count();
      if running >= SRV_TABS_MAX { return Err(format!("{running} terminal tabs run on this machine already: stop one first (tern_run with stop and its tab id; tern_terminal lists them)")) } }
    let tid = format!("srv-{}", crate::core::store::uid());
    // a channel nobody reads: the tab's output is kept for the devices that come later
    let (tx, _) = mpsc::unbounded_channel::<Msg>();
    // its output goes out as a device's terminal ("pty:…"), so a device that opens the tab gets it as its own
    spawn_pty(inner, &srv_key(&tid), &format!("pty:{tid}"), root, Some(cmd), 50, 160, Some(("", "")), 0, &tx)?;
    let t = SrvTab { tid, title: title.chars().take(60).collect(), cmd: cmd.to_string(), root: root.to_string(), started: now_ms() };
    // (locks always in this order: the sessions, then the tabs)
    let mut m = inner.sess.lock().unwrap();
    let mut tabs = inner.tabs.lock().unwrap();
    tabs.push(t.clone());
    // the oldest finished tabs go first
    while tabs.len() > SRV_TABS_MAX {
        let Some(i) = tabs.iter().position(|x| m.get(&srv_key(&x.tid)).is_none_or(|s| s.done)) else { break };
        let gone = tabs.remove(i); m.remove(&srv_key(&gone.tid));
    }
    Ok(t)
}
fn tabs_of(inner: &Inner, root: &str) -> Vec<SrvTab> {
    let r = root.trim_end_matches('/');
    inner.tabs.lock().unwrap().iter().filter(|t| t.root == r || t.root.starts_with(&format!("{r}/")) || r.starts_with(&format!("{}/", t.root))).cloned().collect()
}
/// Tern's tools of a session no device shows: what needs no window is done here, the rest says so at once.
async fn no_window(inner: &Arc<Inner>, cwd: &str, tool: &str, a: &serde_json::Value) -> Result<String, String> {
    // the folder Claude runs in (its project, or its worktree)
    if cwd.is_empty() { return Err("This session ended on this machine".into()) }
    let root = cwd.to_string();
    match tool {
        "tern_help" => Ok(crate::core::manual::help(a["topic"].as_str().unwrap_or(""), a["search"].as_str().unwrap_or(""), &crate::core::keymap::load().0)),
        "tern_tasks" => { let r = cwd.to_string(); blocking(move || { let (info, tc) = (crate::core::files::run::project_info_impl(&r), crate::core::runtimes::toolchain(&r, "", "")); Ok(crate::core::tasks::tasks_text(&crate::core::tasks::all_tasks(&info, crate::core::tasks::low_ram_for("auto", tc.mem_gb), None, crate::core::tasks::detect_tasks(&r)), &tc)) }).await }
        "tern_terminal" => {
            let lines = a["lines"].as_u64().unwrap_or(200).clamp(1, 2000) as usize;
            let tabs = tabs_of(inner, &root);
            match a["tab"].as_str().filter(|s| !s.is_empty()) {
                Some(id) => tabs.iter().find(|t| t.tid == id).map(|t| srv_tab_text(inner, t, lines)).ok_or(format!("No terminal tab {id} on this machine (with no Tern window open, only the tabs it opened for you are here): tern_terminal without a tab lists them")),
                None => Ok(if tabs.is_empty() { "No terminal tabs opened on this machine while no Tern window is open (the user's own tabs show when their Tern is open)".into() } else { tabs.iter().map(|t| srv_tab_text(inner, t, 0) + &format!(" · {}", t.cmd.chars().take(200).collect::<String>())).collect::<Vec<_>>().join("\n") }),
            }
        }
        "tern_run" => {
            if let Some(id) = a["stop"].as_str().filter(|s| !s.is_empty()) {
                { let mut m = inner.sess.lock().unwrap(); let s = m.get_mut(&srv_key(id)).filter(|s| !s.done).ok_or(format!("No running terminal tab {id}"))?; end_terminal(s); }
                for _ in 0..50 { if inner.sess.lock().unwrap().get(&srv_key(id)).is_none_or(|s| s.done) { return Ok(format!("Stopped {id}")) } tokio::time::sleep(std::time::Duration::from_millis(100)).await; }
                return Err(format!("{id} did not end yet (it was told to stop; tern_terminal shows when it has)"))
            }
            let (title, cmd) = if let Some(task) = a["task"].as_str().filter(|s| !s.is_empty()) {
                let (r, task) = (cwd.to_string(), task.to_string());
                blocking(move || {
                    let (info, tc) = (crate::core::files::run::project_info_impl(&r), crate::core::runtimes::toolchain(&r, "", ""));
                    let all = crate::core::tasks::all_tasks(&info, crate::core::tasks::low_ram_for("auto", tc.mem_gb), None, crate::core::tasks::detect_tasks(&r));
                    let t = all.into_iter().find(|t| t.id == task).ok_or(format!("No task {task}: tern_tasks lists them"))?;
                    let miss = crate::core::tasks::missing_tools(&t, Some(&tc));
                    if let Some(why) = crate::core::tasks::refused(&t) { return Err(why) }
                    if !miss.is_empty() { return Err(format!("{} needs {} first", t.title, miss.iter().map(|m| format!("{} ({})", m.0, m.1)).collect::<Vec<_>>().join(", "))) }
                    Ok((t.title.clone(), crate::core::tasks::task_command(&t)))
                }).await?
            } else if let Some(c) = a["command"].as_str().filter(|s| !s.trim().is_empty()) {
                (a["title"].as_str().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| c.chars().take(40).collect()), c.to_string())
            } else { return Err("Give a task id (tern_tasks) or a command".into()) };
            let t = srv_run(inner, cwd, &title, &cmd)?;
            let wait = a["wait_seconds"].as_u64().unwrap_or(120).min(600);
            let start = std::time::Instant::now();
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                let done = inner.sess.lock().unwrap().get(&srv_key(&t.tid)).is_none_or(|s| s.done);
                if done || start.elapsed().as_secs() >= wait { return Ok(srv_tab_text(inner, &t, 150)) }
            }
        }
        "tern_files" => { let (r, a) = (root.clone(), a.clone()); blocking(move || files_here(&r, &a)).await }
        // (0.8.5) packages and runtimes: listed here, commands run in a tab of this machine like tern_run's
        "tern_packages" | "tern_runtimes" => {
            let (r, a2, t) = (root.clone(), a.clone(), tool.to_string());
            match blocking(move || if t == "tern_packages" { crate::core::packages::tool(&r, &a2) } else { crate::core::runtimes::tool(&r, &a2, ("", "")) }).await? {
                crate::core::packages::ToolAns::Text(t) => Ok(t),
                crate::core::packages::ToolAns::Run { title, cmd } => {
                    let t = srv_run(inner, cwd, &title, &cmd)?;
                    let wait = a["wait_seconds"].as_u64().unwrap_or(120).min(600); let start = std::time::Instant::now();
                    // (the answer starts with the exact command Tern ran)
                    loop { tokio::time::sleep(std::time::Duration::from_millis(400)).await; if inner.sess.lock().unwrap().get(&srv_key(&t.tid)).is_none_or(|s| s.done) || start.elapsed().as_secs() >= wait { return Ok(format!("Command: {cmd}\n{}", srv_tab_text(inner, &t, 150))) } }
                }
            }
        }
        "tern_sessions" => {
            let v = sessions_of(inner, &root, "");
            let list: Vec<String> = v.as_array().into_iter().flatten().map(|e| format!("{} · {} · {}{} · {}{}", e["sid"].as_str().unwrap_or(""), if e["title"].as_str().unwrap_or("").is_empty() { "(no name yet)" } else { e["title"].as_str().unwrap_or("") },
                if e["waiting"] == true { "waiting for the user" } else if e["busy"] == true { "working" } else if e["running"] == true { "free" } else { "not running (starts at its next message)" },
                e["model"].as_str().filter(|m| !m.is_empty()).map(|m| format!(" · {m}")).unwrap_or_default(), e["cwd"].as_str().unwrap_or(""),
                e["role"].as_str().filter(|r| !r.is_empty()).map(|r| format!(" · {r}")).unwrap_or_default())).collect();
            Ok(if list.is_empty() { "No sessions of this project on this machine".into() } else { format!("Sessions of this project on this machine (no Tern window is open, so tasks and the Inbox are not here yet):\n{}", list.join("\n")) })
        }
        _ => Err(format!("No Tern window shows this session now (the user's laptop is closed or Tern is quit), and {tool} needs one. Carry on without it (tern_run, tern_terminal, tern_tasks, tern_packages, tern_runtimes, tern_files, tern_sessions and tern_help work here), or leave it for when the user is back.")),
    }
}
/// A path with "." and ".." taken out (without asking the disk).
fn lexical(p: &str) -> String {
    let mut out: Vec<&str> = vec![];
    for c in p.split('/') { match c { "" | "." => {} ".." => { out.pop(); } x => out.push(x) } }
    format!("/{}", out.join("/"))
}
/// tern_files on this machine (no window to update): move, rename, or trash (the freedesktop or macOS Trash).
fn files_here(root: &str, a: &serde_json::Value) -> Result<String, String> {
    let abs = |p: &str| if p.starts_with('/') { p.to_string() } else { format!("{}/{}", root.trim_end_matches('/'), p.trim_start_matches("./")) };
    let paths: Vec<String> = a["paths"].as_array().map(|v| v.iter().filter_map(|x| x.as_str()).map(abs).collect()).unwrap_or_default();
    if paths.is_empty() { return Err("Give paths".into()) }
    // ".." is refused outright: through a link it could lead anywhere (the check and the move must mean one place)
    let dotdot = |p: &str| p.split('/').any(|c| c == "..");
    if paths.iter().any(|p| dotdot(p)) || a["to"].as_str().is_some_and(dotdot) { return Err("Give paths without \"..\" (relative to the project, or absolute inside it)".into()) }
    let base = root.trim_end_matches('/');
    if base.is_empty() { return Err("No project folder".into()) }
    // the real place: links inside the project that lead out of it do not count as inside
    let real_base = std::fs::canonicalize(base).map(|p| p.to_string_lossy().to_string()).unwrap_or(base.to_string());
    let real = |p: &str| { let n = lexical(p); let mut cur = std::path::PathBuf::from(&n); let mut rest: Vec<std::ffi::OsString> = vec![];
        loop { if let Ok(r) = std::fs::canonicalize(&cur) { let mut r = r; for x in rest.iter().rev() { r.push(x); } return r.to_string_lossy().to_string() }
            match (cur.file_name().map(|x| x.to_os_string()), cur.parent().map(|x| x.to_path_buf())) { (Some(f), Some(par)) => { rest.push(f); cur = par; } _ => return n } } };
    let inside = |p: &str| { let n = lexical(p); let r = real(p); (n == base || n.starts_with(&format!("{base}/"))) && (r == real_base || r.starts_with(&format!("{real_base}/"))) };
    if let Some(out) = paths.iter().find(|p| !inside(p)) { return Err(format!("{out} is not in this project")) }
    let parent = |p: &str| p.rsplit_once('/').map(|x| x.0.to_string()).unwrap_or_default();
    match a["op"].as_str().unwrap_or("") {
        "trash" => {
            if paths.iter().any(|p| lexical(p) == base || real(p) == real_base) { return Err("Not the project folder itself".into()) }
            let done: Vec<(String, String)> = serde_json::from_value(crate::core::xfer::op(&paths[0], serde_json::json!({"op": "trash", "paths": paths}))?).map_err(|e| e.to_string())?;
            Ok(format!("Moved {} item(s) to the Trash (the user can put them back)", done.len()))
        }
        "rename" | "move" => {
            let to = a["to"].as_str().filter(|s| !s.is_empty()).ok_or("Give `to`")?;
            let pairs: Vec<(String, String)> = if a["op"] == "rename" {
                if paths.len() != 1 { return Err("rename: one path".into()) }
                vec![(paths[0].clone(), if to.contains('/') { abs(to) } else { format!("{}/{to}", parent(&paths[0])) })]
            } else { let d = abs(to); paths.iter().map(|p| (p.clone(), format!("{d}/{}", crate::core::xfer::base(p)))).collect() };
            if let Some(out) = pairs.iter().find(|x| !inside(&x.1)) { return Err(format!("{} is not in this project", out.1)) }
            for (f, t) in &pairs {
                if a["op"] == "move" { let _ = crate::core::xfer::op(t, serde_json::json!({"op": "new_dir", "path": parent(t)})); }
                crate::core::xfer::op(f, serde_json::json!({"op": "rename", "from": f, "to": t}))?;
            }
            Ok(format!("Done: {}", pairs.iter().map(|(f, t)| format!("{f} → {t}")).collect::<Vec<_>>().join(", ")))
        }
        o => Err(format!("op must be move, rename or trash (not {o})")),
    }
}

#[allow(clippy::too_many_arguments)]
/// Claude Code permission rules that keep its tools and commands out of a folder (Read and Edit, and Bash commands that
/// name it, in the forms a command can name it).
pub fn deny_rules_for(dir: &std::path::Path) -> Vec<String> {
    let abs = dir.to_string_lossy().trim_end_matches('/').to_string();
    if abs.len() < 4 { return vec![] }
    let mut deny = vec![format!("Read(/{abs}/**)"), format!("Edit(/{abs}/**)"), format!("Bash(*{abs}*)")];
    if let Some(rel) = std::env::var("HOME").ok().and_then(|h| abs.strip_prefix(&format!("{}/", h.trim_end_matches('/'))).map(String::from)) { deny.push(format!("Bash(*~/{rel}*)")); deny.push(format!("Bash(*$HOME/{rel}*)")); deny.push(format!("Bash(*${{HOME}}/{rel}*)")); }
    // the folder's last part on its own (a `cd` there first, then a relative path)
    if let Some(last) = dir.file_name().map(|n| n.to_string_lossy().to_string()).filter(|n| n.len() >= 5) { deny.push(format!("Bash(*{last}/remote*)")); }
    deny
}
/// (0.10.0) What every Claude session here is kept from: Tern's folder (`dir`) and Claude's shell wrapper, which hides
/// the key from its commands.
pub fn guard_rules(dir: &std::path::Path) -> Vec<String> {
    let mut d = deny_rules_for(dir);
    d.extend(crate::core::netvia::wrapper_deny_rules());
    d
}
/// (0.8.1) Tern's own folder on this machine (its ID key, the variables, the connectors' secrets) is not Claude's to
/// read or change: deny rules for Read, Edit and Bash on it, added to the session's settings (merged with what a run
/// sets: its sandbox).
pub fn guard_args(inner: &Inner, mut args: Vec<String>) -> Vec<String> {
    let dir = inner.dir.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| inner.dir.clone());
    let deny = guard_rules(&dir);
    match args.iter().position(|a| a == "--settings") {
        Some(i) if i + 1 < args.len() => {
            // a settings file (not JSON) stays as it is: Claude Code reads one --settings
            if let Ok(mut v) = serde_json::from_str::<serde_json::Value>(&args[i + 1]) {
                let have: Vec<serde_json::Value> = v["permissions"]["deny"].as_array().cloned().unwrap_or_default();
                v["permissions"]["deny"] = serde_json::Value::Array(have.into_iter().chain(deny.into_iter().map(serde_json::Value::String)).collect());
                args[i + 1] = v.to_string();
            }
        }
        _ => { args.push("--settings".into()); args.push(serde_json::json!({ "permissions": { "deny": deny } }).to_string()); }
    }
    args
}
fn spawn_claude(inner: &Arc<Inner>, key: &str, sid: &str, args: &[String], cwd: &str, model: &str, no: u64, tx: &mpsc::UnboundedSender<Msg>, base_rev: u64, cred: &Cred, proj: &str) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let path = format!("{}:/opt/homebrew/bin:/usr/local/bin", std::env::var("PATH").unwrap_or_default());
    let args = guard_args(inner, with_own_exe(args));
    // (0.10.0) This Mac's engine (the window's automations and team tasks): the project's network and Claude account
    // as the window chose them, the same as its Decide and Act steps (they ran on this Mac's sign-in and network)
    let (net, acct, gone) = local_choices(cred, proj)?;
    // (0.15.0) the account it runs with, as the child gets it: the project's choice, else the credential, else this
    // machine's own environment (its sign-in when none has a key)
    let own: Vec<(String, String)> = std::env::vars().filter(|(k, _)| !gone.contains(&k.as_str())).collect();
    let cred_key: Vec<(String, String)> = match cred { Cred::Key(k, _) => vec![("ANTHROPIC_API_KEY".into(), k.clone())], Cred::Login => vec![] };
    let acct_key = crate::core::usage::acct_key(acct.iter().chain(cred_key.iter()).chain(own.iter()).map(|(k, v)| (k.as_str(), v.as_str())));
    forget_ended(inner);
    let claude = if std::path::Path::new(&inner.claude).exists() { inner.claude.clone() } else { crate::backend::claude_bin() };
    let mut cmd = Command::new(&claude); cred_env(&mut cmd, cred);
    for k in gone { cmd.env_remove(k); }
    cmd.envs(net).envs(acct);
    // (0.10.0) the project's runtimes chosen on this machine, as its terminals and Run tasks here have them
    let rt = crate::core::runtimes::session_env(if proj.is_empty() { cwd } else { proj }, &path);
    let path = rt.iter().find(|x| x.0 == "PATH").map(|x| x.1.clone()).unwrap_or(path);
    cmd.envs(rt.into_iter().filter(|x| x.0 != "PATH"));
    let mut child = cmd.args(&args).current_dir(cwd).env("PATH", path).env("TERN_SESSION_MODEL", model).envs(crate::core::engine::STREAM_ENV)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| if !std::path::Path::new(cwd).is_dir() { format!("The folder {cwd} is not there on {} (moved or deleted?)", inner.name) } else { format!("Could not start claude on {}: {e}", inner.name) })?;
    let pid = child.id();
    let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    inner.sess.lock().unwrap().insert(key.to_string(), HostSess { cwd: String::new(), busy: false, pid, stdin: child.stdin.take().map(|s| input(Box::new(s))), pty: None, log: VecDeque::new(), next: 0, sinks: vec![(no, tx.clone())], done: false, rev: base_rev, mark: 0, waiting: vec![], last_writer: None, epoch: new_epoch(), convo: None, touched: vec![], bytes: 0, small_log: false, ended: None, acct: String::new() });
    if let Some(s) = inner.sess.lock().unwrap().get_mut(key) { s.cwd = cwd.to_string(); s.acct = acct_key.clone(); }
    let push = { let inner = inner.clone(); let (key, sid) = (key.to_string(), sid.to_string()); let book = plan_book(&inner); move |ev: SessEv| {
        let mut m = inner.sess.lock().unwrap();
        let Some(s) = m.get_mut(&key).filter(|s| s.pid == pid) else { return };
        s.next += 1; let seq = s.next;
        if matches!(ev, SessEv::Exited(_)) { s.done = true; s.stdin = None; s.busy = false; s.waiting.clear(); }
        let mut note: Option<(u64, String, bool)> = None;
        let mut answered_here = false;
        let mut turn_end: Option<(bool, bool)> = None;
        let mut goes_on = false;
        let mut turn = TurnDone::default();
        let ended = matches!(ev, SessEv::Exited(_));
        let mut waiting_alone: Option<String> = None;
        let mut cost_now = 0.0f64;
        let mut rates: Vec<(String, crate::core::usage::Seen)> = vec![];
        if let SessEv::Line(l) = &ev {
            let ours = !l.starts_with("{\"type\":\"tern");
            // the conversation, kept here too (the machine knows each turn's answer, with no window)
            if ours {
                let cwd = s.cwd.clone(); let now = now_ms();
                for e in crate::core::claude::parse(l, &cwd) {
                    if let crate::core::claude::Ev::Blocks { touched, .. } = &e { for f in touched { if !s.touched.contains(f) { s.touched.push(f.clone()); } } }
                    if let crate::core::claude::Ev::Result { error, interrupted, .. } = &e { turn_end = Some((*error, *interrupted)); }
                    let interrupted = matches!(&e, crate::core::claude::Ev::Result { interrupted: true, .. });
                    // (0.15.0) the plan windows of its account: kept here, the machine that runs it (any device asks)
                    if let crate::core::claude::Ev::Rate { five, week } = &e { rates.push((s.acct.clone(), crate::core::usage::Seen { five: five.clone(), week: week.clone(), at: now })); }
                    let c = s.convo.get_or_insert_with(Default::default);
                    let before = c.cost;
                    crate::core::session::reduce(c, e, now);
                    // (0.18.2) interrupted to read a message that waits: Claude goes on with it, and so does its task
                    goes_on = !c.waits.is_empty(); if interrupted && goes_on { turn_end = None; }
                    if c.cost > before { cost_now += c.cost - before; }
                    if c.msgs.len() > 600 { let n = c.msgs.len() - 400; c.msgs.drop_first(n); }
                }
            }
            if ours && l.contains("\"type\":\"result\"") { s.busy = goes_on; }
            if ours && super::proto::turn_line(l) { s.rev += 1; s.mark = seq; note = Some((s.rev, String::new(), l.contains("\"type\":\"result\""))); }
            if ours && l.contains("\"subtype\":\"init\"") { if let Some(id) = serde_json::from_str::<serde_json::Value>(l).ok().and_then(|j| j["session_id"].as_str().map(String::from)) { note = Some((s.rev, id, true)); } }
            // a question Claude waits on: shown to a device that joins later, until someone answers
            if ours && l.contains("\"control_request\"") { if let Ok(j) = serde_json::from_str::<serde_json::Value>(l) { if j["type"] == "control_request" && j["request"]["subtype"] == "can_use_tool" {
                // a database or Docker action the user set to Auto is answered here, once, by the machine's rules
                // (devices showing the session leave it: "auto_answers")
                let auto = crate::core::db::mcp::auto_answer(&s.cwd, &j);
                match (auto, s.stdin.as_ref()) {
                    (Some(a), Some(w)) => { let mut b = a.clone().into_bytes(); b.push(b'\n'); let _ = w.send(b); answered_here = true; }
                    _ => { s.waiting.push((j["request_id"].as_str().unwrap_or("").to_string(), seq)); if s.sinks.is_empty() { waiting_alone = Some(format!("May it use {}?", j["request"]["tool_name"].as_str().unwrap_or("a tool"))); } }
                }
            } } }
            if ours && l.contains("\"control_cancel_request\"") { if let Ok(j) = serde_json::from_str::<serde_json::Value>(l) { let rid = j["request_id"].as_str().unwrap_or(""); s.waiting.retain(|(r, _)| r != rid); } }
        }
        // (0.16.1) taken now: its session may be ended, or its next message sent, before the team looks at the turn
        if turn_end.is_some() && key == sid { turn = turn_done(s); super::serverteam::turn_ending(&inner, &sid); }
        // a question answered here by an Auto rule is not shown to the devices (nobody needs to answer it)
        if !answered_here { fan_out(s, &sid, seq, &ev, None); keep(s, seq, ev); }
        drop(m);
        // (kept on disk after the sessions' lock is let go)
        for (acct, seen) in rates { crate::core::usage::note(&book, &acct, seen); }
        // a turn ended: the machine's team goes on (its task's report, checks, the next task), with or without a window
        if cost_now > 0.0 && key == sid { let e = reg_load(&inner.dir).into_iter().find(|e| e.sid == sid); if let Some(e) = e { add_usage(&inner, &e.by_id, &e.account, cost_now); } }
        if let Some((failed, stopped)) = turn_end { if key == sid { let (i, s2) = (inner.clone(), sid.clone()); std::thread::spawn(move || { #[cfg(test)] std::thread::sleep(std::time::Duration::from_millis(2 * super::serverruns::STEP_GAP.load(std::sync::atomic::Ordering::Relaxed))); let _done = super::serverteam::TurnEnding(i.clone(), s2.clone()); super::serverteam::turn_end(&i, &s2, failed, stopped, turn) }); } }
        // B1: its Claude ended (with a task working it ends as failed); a question nobody can answer now is announced
        if ended && key == sid { let (i, s2) = (inner.clone(), sid.clone()); std::thread::spawn(move || super::serverteam::claude_ended(&i, &s2)); }
        if let Some(w) = waiting_alone { if key == sid { let (i, s2) = (inner.clone(), sid.clone()); std::thread::spawn(move || super::serverteam::notice_waiting(&i, &s2, &w)); } }
        // the list on disk: what happened (written at the end of a turn and when Claude names its session)
        if let Some((rev, id, _)) = note { if key == sid && !sid.contains('~') { let now = now_ms(); reg_touch(&inner, &sid, |e| { e.rev = rev; e.last = now; if !id.is_empty() { e.claude_id = id; } }); } }
    } };
    let push = Arc::new(push);
    // Tern's tools in this session ask the window of the Mac that started it (ask_guest)
    { let p = push.clone(); SINKS.lock().unwrap().get_or_insert_with(HashMap::new).insert(sid.to_string(), (pid, Arc::new(move |ev| p(ev)), Arc::downgrade(inner))); }
    let p2 = push.clone();
    let sid_end = sid.to_string();
    std::thread::spawn(move || { let mut err = String::new(); for l in BufReader::new(stderr).lines().map_while(Result::ok) { if crate::core::trust::is_untrusted_notice(&l) { p2(SessEv::Stderr(l)); continue } err.push_str(&l); err.push('\n'); } if !err.trim().is_empty() { p2(SessEv::Stderr(err)); } });
    std::thread::spawn(move || {
        for l in BufReader::new(stdout).lines().map_while(Result::ok) { push(SessEv::Line(l)); }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        push(SessEv::Exited(code));
        if let Some(m) = SINKS.lock().unwrap().as_mut() { if m.get(&sid_end).is_some_and(|x| x.0 == pid) { m.remove(&sid_end); } }
    });
    Ok(())
}

/// A terminal on this Mac for a guest: a login shell (or a command in it), like Tern's own terminal.
#[allow(clippy::too_many_arguments)]
fn spawn_pty(inner: &Arc<Inner>, key: &str, tid: &str, cwd: &str, cmd: Option<&str>, rows: u16, cols: u16, task_env: Option<(&str, &str)>, no: u64, tx: &mpsc::UnboundedSender<Msg>) -> Result<(), String> {
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    use std::io::Read;
    let pair = native_pty_system().openpty(PtySize { rows: rows.max(2), cols: cols.max(10), pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
    let mut c = CommandBuilder::new(crate::core::fsx::user_shell());
    // the project's runtimes chosen here (0.8.5), and for builds (Gradle, Xcode) this Mac's JDK and SDK (the project's
    // own when set: paths on this Mac); one function makes it for every terminal (core/runtimes.rs)
    let mut env = crate::core::runtimes::term_env(cwd, task_env);
    for a in crate::core::runtimes::shell_args(&crate::core::fsx::user_shell(), cmd, &mut env) { c.arg(a); }
    c.cwd(cwd); c.env("TERM", "xterm-256color"); c.env("PATH", crate::backend::extras::full_path());
    for (k, v) in env { c.env(k, v); }
    let mut child = pair.slave.spawn_command(c).map_err(|e| format!("Could not open a terminal on the other machine: {e}"))?;
    drop(pair.slave);
    let pid = child.process_id().unwrap_or(0);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    inner.sess.lock().unwrap().insert(key.to_string(), HostSess { cwd: String::new(), busy: false, pid, stdin: Some(input(writer)), pty: Some(pair.master), log: VecDeque::new(), next: 0, sinks: vec![(no, tx.clone())], done: false, rev: 0, mark: 0, waiting: vec![], last_writer: None, epoch: new_epoch(), convo: None, touched: vec![], bytes: 0, small_log: false, ended: None, acct: String::new() });
    if let Some(s) = inner.sess.lock().unwrap().get_mut(key) { s.cwd = cwd.to_string(); }
    let (inner2, key2, tid2) = (inner.clone(), key.to_string(), tid.to_string());
    let push = move |ev: SessEv| {
        let mut m = inner2.sess.lock().unwrap();
        let Some(s) = m.get_mut(&key2).filter(|s| s.pid == pid) else { return };
        s.next += 1; let seq = s.next;
        if matches!(ev, SessEv::Exited(_)) { s.done = true; s.stdin = None; s.pty = None; }
        fan_out(s, &tid2, seq, &ev, None);
        keep(s, seq, ev);
    };
    // the tab ends when its shell ends (a program it left in the background keeps the terminal open, as in
    // Terminal.app, but the tab is finished); what the shell wrote last is read first
    let push = Arc::new(push); let p2 = push.clone();
    std::thread::spawn(move || {
        use base64::Engine;
        let mut buf = [0u8; 16384];
        while let Ok(n) = reader.read(&mut buf) { if n == 0 { break } TERM_OUT.store(now_ms(), Ordering::Relaxed); p2(SessEv::Bytes(base64::engine::general_purpose::STANDARD.encode(&buf[..n]))); }
    });
    std::thread::spawn(move || {
        let code = child.wait().ok().map(|s| s.exit_code() as i32).unwrap_or(-1);
        std::thread::sleep(std::time::Duration::from_millis(300));
        push(SessEv::Exited(code));
    });
    Ok(())
}

/// Load (1 minute), processors, memory (total and available, GB), the disk of the home folder (free and total, GB),
/// and what Tern runs here now.
pub fn machine_load(inner: &Inner) -> serde_json::Value {
    let load = { let mut l = [0f64; 3]; if unsafe { libc::getloadavg(l.as_mut_ptr(), 3) } >= 1 { l[0] } else { -1.0 } };
    let cpus = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let gb = |b: u64| (b as f64 / 1_073_741_824.0 * 10.0).round() / 10.0;
    let (mem_total, mem_avail) = mem_now();
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let (disk_free, disk_total) = disk_of(&home);
    let states: Vec<(bool, bool)> = reg_load(&inner.dir).iter().map(|e| { let (r, b, _) = sess_state(inner, &e.sid); (r, b) }).collect();
    let (claude, busy) = (states.iter().filter(|s| s.0).count(), states.iter().filter(|s| s.1).count());
    serde_json::json!({ "restart_at": RESTART_AT.load(Ordering::Relaxed), "load": (load * 100.0).round() / 100.0, "cpus": cpus, "mem_total_gb": gb(mem_total), "mem_free_gb": gb(mem_avail), "disk_free_gb": gb(disk_free), "disk_total_gb": gb(disk_total), "disk_low": disk_low(disk_free, disk_total), "server": inner.cfg.lock().unwrap().server, "browser": crate::core::browser::enabled(), "browser_missing": crate::core::browser::missing(), "disk_path": home, "sessions": claude, "working": busy, "tabs": inner.tabs.lock().unwrap().len() })
}
/// Whether a disk is almost full: under 1 GB, under 5%, or under 5 GB when that is also under 15% (a small disk
/// half empty is not almost full). One rule: the machine says it, the window shows it.
pub fn disk_low(free: u64, total: u64) -> bool { total > 0 && (free < 1 << 30 || free * 20 < total || (free < 5 << 30 && free * 100 < total * 15)) }
/// Free and total bytes of the disk a folder is on.
pub fn disk_of(path: &str) -> (u64, u64) {
    let Ok(c) = std::ffi::CString::new(path) else { return (0, 0) };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(c.as_ptr(), &mut st) } != 0 { return (0, 0) }
    let f = st.f_frsize as u64;
    (st.f_bavail as u64 * f, st.f_blocks as u64 * f)
}
/// Total and available memory, bytes.
fn mem_now() -> (u64, u64) {
    #[cfg(target_os = "linux")] {
        let t = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
        let kb = |k: &str| t.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
        return (kb("MemTotal:"), kb("MemAvailable:"))
    }
    #[allow(unreachable_code)]
    {
        let total = (crate::core::files::run::mem_gb() * 1_073_741_824.0) as u64;
        // macOS: free + inactive + purgeable pages (what vm_stat calls available)
        let o = std::process::Command::new("vm_stat").output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        let page = o.lines().next().and_then(|l| l.split("page size of ").nth(1)).and_then(|x| x.split_whitespace().next()).and_then(|x| x.parse::<u64>().ok()).unwrap_or(16384);
        let n = |k: &str| o.lines().find(|l| l.starts_with(k)).and_then(|l| l.split(':').nth(1)).and_then(|v| v.trim().trim_end_matches('.').parse::<u64>().ok()).unwrap_or(0);
        (total, (n("Pages free") + n("Pages inactive") + n("Pages purgeable")) * page)
    }
}
/// Every few minutes: a disk that is almost full is said to the people of every project here (before Claude, git or a
/// build fail on it), once every 6 hours while it stays so.
pub(crate) fn watch_disk(inner: &Arc<Inner>) {
    static LAST: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    // (tests: never this Mac's own disk)
    if cfg!(test) { return }
    let now = now_ms();
    if now.saturating_sub(LAST.load(std::sync::atomic::Ordering::SeqCst)) < 6 * 3600 * 1000 { return }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let (free, total) = disk_of(&home);
    // the home folder's disk, and the server's own folder's when it is on another one (TERN_SERVER_DIR)
    let sd = crate::core::server::dir();
    let (free, total) = if disk_low(free, total) { (free, total) } else { match disk_of(&sd.to_string_lossy()) { (f, t) if disk_low(f, t) => (f, t), _ => return } };
    LAST.store(now, std::sync::atomic::Ordering::SeqCst);
    eprintln!("tern: the disk is almost full ({:.1} GB free of {:.0} GB)", free as f64 / 1_073_741_824.0, total as f64 / 1_073_741_824.0);
    let msg = format!("{:.1} GB free of {:.0} GB. Claude, git and builds fail when it is full: free some space there (old builds, logs, Docker images).", free as f64 / 1_073_741_824.0, total as f64 / 1_073_741_824.0);
    let roots: std::collections::BTreeSet<String> = reg_load(&inner.dir).into_iter().map(|e| if e.project.is_empty() { e.cwd } else { e.project }).collect();
    // in every project's notices, one notification for the machine
    let title = format!("{} is almost out of disk", inner.name);
    for r in roots { super::serverteam::notice_quiet(inner, &r, &title, &msg); }
    notify_ui(inner, &title, &msg);
}
/// A session's conversation from Claude's transcript here (fitted like the transcript: long outputs cut, the oldest
/// messages left out when it is too large to send).
pub fn conversation_of(e: &RegEntry) -> crate::core::msgs::Msgs {
    if e.claude_id.is_empty() { return Default::default() }
    let lines = fit_transcript(crate::core::files::transcript(&e.cwd, &e.claude_id));
    crate::core::claude::msgs_from_transcript(&lines, &e.cwd)
}
/// A transcript small enough to send: very long texts in a line (pictures, huge tool results) left out, then the
/// newest lines that fit in 12 MB.
pub fn fit_transcript(lines: Vec<String>) -> Vec<String> {
    const LINE: usize = 256 * 1024; const PART: usize = 64 * 1024; const ALL: usize = 12 * 1024 * 1024;
    fn cut(v: &mut serde_json::Value) { match v { serde_json::Value::String(t) if t.len() > PART => *t = "[left out: too large to show]".into(), serde_json::Value::Array(a) => a.iter_mut().for_each(cut), serde_json::Value::Object(o) => o.values_mut().for_each(cut), _ => {} } }
    fn cut_to(v: &mut serde_json::Value, max: usize) { match v { serde_json::Value::String(t) if t.len() > max => { let mut e = max; while !t.is_char_boundary(e) { e -= 1; } t.truncate(e); t.push_str(" […]"); } serde_json::Value::Array(a) => a.iter_mut().for_each(|x| cut_to(x, max)), serde_json::Value::Object(o) => o.values_mut().for_each(|x| cut_to(x, max)), _ => {} } }
    let mut out: Vec<String> = lines.into_iter().filter_map(|l| {
        if l.len() <= LINE { return Some(l) }
        let mut j: serde_json::Value = serde_json::from_str(&l).ok()?; cut(&mut j);
        // still too long (many parts): each part shorter, until it fits
        for max in [16 * 1024, 4 * 1024, 1024, 256] { if j.to_string().len() <= LINE { break } cut_to(&mut j, max); }
        Some(j.to_string()).filter(|t| t.len() <= LINE)
    }).collect();
    let mut total = 0; let mut keep = out.len();
    for (i, l) in out.iter().enumerate().rev() { total += l.len() + 8; if total > ALL { break } keep = i; }
    out.drain(..keep);
    out
}
/// Tern's helpers a guest may run here (each takes its folder on this Mac).
pub fn call(f: &str, a: &serde_json::Value) -> Result<serde_json::Value, String> {
    use crate::core::files;
    use serde_json::json;
    let s = |k: &str| a[k].as_str().unwrap_or_default().to_string();
    let b = |k: &str| a[k].as_bool().unwrap_or(false);
    Ok(match f {
        "history" => json!(files::history(&s("root"))),
        "transcript" => json!(fit_transcript(files::transcript(&s("root"), &s("id")))),
        "rewind" => json!(files::rewind(&s("root"), &s("id"), a["keep"].as_u64().unwrap_or(0) as usize)?),
        "slash" => json!(files::slash(&s("root"))),
        // (0.18.2) files over 5 MB: what of one is shown (core/bigfile.rs), and its saves
        "big" => crate::core::bigfile::serve(a)?,
        "big_save" if a["hash"].is_null() => crate::core::bigfile::serve_piece(a)?,
        "big_save" => { let (p, base) = (s("path"), a["base"].as_str()); let l = file_lock(&p); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
            let text = crate::core::bigfile::take_pieces(&s("id"), &s("hash"))?; may_write(&p, &text, base)?; crate::core::fsx::write_file(&p, &text)?; crate::core::localhistory::snapshot_later(&p, Some(text), "Saved", ""); crate::core::bigfile::serve(&json!({"op": "look", "path": p}))? }
        "shell" => json!(files::shell_exec(&s("cwd"), &s("cmd"))?),
        // a settings or memory file (Claude's, on this machine): none is no error; at most 4 MB
        "text_get" => { let p = s("path"); let l = file_lock(&p); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
            match std::fs::metadata(&p) { Ok(m) if m.len() > 4 << 20 => return Err("The file is too large to show here".into()), Ok(_) => json!(std::fs::read_to_string(&p).map_err(|e| e.to_string())?), Err(e) if e.kind() == std::io::ErrorKind::NotFound => serde_json::Value::Null, Err(e) => return Err(e.to_string()) } }
        // a JSON settings file changed by a merge patch, on the file as it is now
        "json_patch" => { let p = s("path"); let patch: serde_json::Value = serde_json::from_str(&s("patch")).map_err(|e| e.to_string())?;
            let l = file_lock(&p); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
            // a file that cannot be read is not written over (only one that is not there yet)
            let cur = match std::fs::read_to_string(&p) { Ok(t) => t, Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(), Err(e) => return Err(format!("Could not read it there: {e}")) };
            let mut v: serde_json::Value = if cur.trim().is_empty() { json!({}) } else { serde_json::from_str(&cur).map_err(|_| "The file there is not valid JSON: fix it first (Raw JSON)".to_string())? };
            super::merge_patch(&mut v, &patch);
            if let Some(d) = std::path::Path::new(&p).parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
            crate::core::fsx::write_file(&p, &(serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"))?; json!(true) }
        "text_put" => { let p = s("path"); let t = s("text"); if t.len() > 4 << 20 { return Err("Too large".into()) }
            let l = file_lock(&p); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
            // changed here since the device read it (another device, Claude, a terminal): not overwritten
            if let Some(b) = a["base"].as_str() { let now = std::fs::read_to_string(&p).ok(); let h = now.as_deref().map(super::proto::text_hash).unwrap_or("none".into()); if h != b { return Err("changed on the other machine since it was read".into()) } }
            if let Some(d) = std::path::Path::new(&p).parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
            crate::core::fsx::write_file(&p, &t)?; json!(true) }
        "files" => json!(files::search_files(&s("root"), a["limit"].as_u64().unwrap_or(200_000) as usize)),
        "index" => {
            let (root, inc) = (s("root"), b("include"));
            let fl: Vec<String> = files::search::walk(&root, inc).filter(|e| e.file_type().is_some_and(|t| t.is_file())).map(|e| e.path().to_string_lossy().to_string()).take(200_000).collect();
            let syms = futures::executor::block_on(files::search::index_symbols(root, Some(inc)));
            json!({ "files": fl, "syms": syms })
        }
        // (0.18.0) what a clicked path means here (core/opener.rs); an HTML file's address on this machine (core/pages.rs)
        "open_target" => crate::core::opener::host_call(a)?,
        "page_address" => crate::core::pages::host_call(a)?,
        "search_text" => json!(files::search::search_text_impl(&s("root"), &s("q"), b("case"), a["limit"].as_u64().unwrap_or(300) as usize, b("include"))),
        // (0.8.5) the project's package managers and runtimes, read here; a runtime chosen for it is kept here
        "packages" => json!(crate::core::packages::detect(std::path::Path::new(&s("root")))),
        "runtimes" => { let root = s("root"); let (jh, ah) = (s("legacy_jh"), s("legacy_ah"));
            // (moved: true only when the old paths are kept here now; the device empties its old fields only then)
            let moved = (!jh.is_empty() || !ah.is_empty()) && crate::core::runtimes::migrate_in(&crate::core::runtimes::file(), &root, Some(&jh), Some(&ah));
            json!(crate::core::runtimes::Report { moved, ..crate::core::runtimes::report(&root, ("", "")) }) }
        // (0.9.1) the Add Package dialog's search, looked up from here
        "pkg_search" => crate::core::pkgsearch::host_call(a)?,
        // (0.9.1) debugging: the project's debug session runs here; devices show it and send commands (core/dap.rs)
        "dap" => crate::core::dap::host_call(a)?,
        "runtimes_set" => { let p = s("path"); crate::core::runtimes::set(&s("root"), &s("kind"), Some(p.as_str()).filter(|p| !p.is_empty()))?; json!(true) }
        "run_info" => { let root = s("root"); json!([files::run::project_info_impl(&root), crate::core::runtimes::toolchain(&root, &s("jh"), &s("ah")), crate::core::tasks::detect_tasks(&root)]) }
        "checkpoint_create" => json!(files::agents::checkpoint_create(s("cwd"), s("label"))),
        "checkpoint_restore" => json!(files::agents::checkpoint_restore(s("cwd"), s("sha"))?),
        "checkpoint_files" => json!(files::agents::checkpoint_files(s("cwd"), s("before"), a["after"].as_str().map(str::to_string))?),
        "lsp_server" => { let (lang, root) = (s("lang"), s("root")); let top = Some(s("top")).filter(|t| root.starts_with(t.as_str()) && !t.is_empty()).unwrap_or(root.clone()); let st = crate::core::lsp_recipes::find_under(&lang, &top, &root, &s("java_home"), &crate::core::lsp_recipes::servers_dir(), &crate::core::lsp_recipes::login_path())?; json!([st.bin, st.args, st.init, st.settings, st.note, st.rt]) }
        // (0.9.1) the runtimes the project's helpers would use now (a choice changed: the window offers a restart)
        "lsp_runtime" => { let root = s("root"); let groups: Vec<String> = serde_json::from_value(a["groups"].clone()).unwrap_or_default();
            json!(groups.iter().map(|g| (g.clone(), crate::core::lsp_recipes::runtime_choice(&root, g).map(|(k, v)| { let l = crate::core::lsp_recipes::runtime_label(&k, v.as_deref()); (k, v, l) }))).collect::<std::collections::HashMap<_, _>>()) }
        // (0.8.4) language helpers set up here, Laravel LSP for this machine's Laravel projects, Settings' list
        "lsp_folder" => json!(crate::core::lsp_project::folder_here(&s("group"), &s("root"), &s("path"))),
        "lsp_langs" => json!(crate::core::lsp_project::langs_here(&s("root"))),
        "lsp_extras" => json!(crate::core::lsp_recipes::extra_groups_here(&s("root"), &s("path"))),
        // whether the project has a formatter of its own here (else Reformat Code uses the language helper)
        // (0.9.1) what a ▶ of the editor's gutter runs here (a test, a program): its command and debug configuration
        "runnable_spec" => crate::core::runnables::host_call(a)?,
        "go_lint" => crate::core::golint::host_call(a)?,
        "formatter_here" => json!(files::formatters::formatter_for(std::path::Path::new(&s("root")), std::path::Path::new(&s("path"))).map(|x| x.0)),
        "lsp_install" => json!(crate::core::lsp_recipes::install_start(&s("group"), &s("root"))?),
        // (0.18.2) the tools of this machine: what is here, the question, the person's answer (core/installs.rs)
        "installs" => crate::core::installs::host_call(a)?,
        "lsp_install_state" => json!(crate::core::lsp_recipes::install_state(&s("group"))),
        "lsp_install_cancel" => { if b("force") { crate::core::lsp_recipes::install_cancel_now(&s("group")); } else { crate::core::lsp_recipes::install_cancel(&s("group")); } json!(true) }
        "lsp_report" => crate::core::lsp_recipes::report(&s("root"), &s("java_home")),
        // ⌘-click without a server (Composer's rules, imports) and a file's structure, read here
        "lsp_resolve" => { let (root, path) = (s("root"), s("path")); let text = a["text"].as_str().map(str::to_string).or_else(|| std::fs::read_to_string(&path).ok()).unwrap_or_default();
            json!(crate::core::resolve::at(&root, &path, &text, a["line"].as_u64().unwrap_or(0) as u32, a["col"].as_u64().unwrap_or(0) as u32)) }
        "lsp_source" => json!(crate::core::lsp_files::in_code_here(&s("root"), serde_json::from_value(a["places"].clone()).unwrap_or_default())),
        "outline" => json!(crate::core::outline::outline_kept(&s("path"), a["text"].as_str())?),
        // (0.9.1) a file's structure after an edit of the unsaved text this machine was given (only the edit comes)
        "outline_edit" => json!(crate::core::outline::outline_edit(&s("path"), &s("base"), a["start"].as_u64().unwrap_or(0) as usize, a["end"].as_u64().unwrap_or(0) as usize, a["text"].as_str().unwrap_or(""))?),
        // the language features of a project worked on from another machine, done here (core/lsp_files.rs)
        "lsp_edit" => { let p = s("path"); let edits: Vec<lsp_types::TextEdit> = serde_json::from_value(a["edits"].clone()).map_err(|e| e.to_string())?;
            let l = file_lock(&p); let _one = l.lock().unwrap_or_else(|e| e.into_inner()); json!(crate::core::lsp_files::edit_here(&p, &edits)?) }
        "lsp_lines" => { let places: Vec<(String, usize)> = serde_json::from_value(a["places"].clone()).map_err(|e| e.to_string())?; json!(crate::core::lsp_files::lines_here(&places)) }
        // (the project's symbols, kept up to date by this machine's watcher while someone asks)
        "lsp_defs" => { let root = s("root"); let _ = crate::core::fswatch::watch_guest(&root); crate::core::fswatch::drop_idle(std::time::Duration::from_secs(300)); json!(crate::core::lsp_files::definitions_here(&root, &s("name"))) }
        // Reformat Code for a file here: the formatter here (set up here the first time), never on the device
        "format" => { let p = s("path"); let l = file_lock(&p); let _one = l.lock().unwrap_or_else(|e| e.into_inner());
            let tool = futures::executor::block_on(files::formatters::format_file(s("root"), p.clone()))?;
            json!({"tool": tool, "text": std::fs::read_to_string(&p).map_err(|e| e.to_string())?}) }
        "trust" => { crate::core::trust::trust_folder(&s("cwd"))?; json!(true) }
        "db" => crate::core::db::ops::host_call(a)?,
        // the connections of a project worked on from another Mac, for its Claude's database tools here
        // the connections kept on this Mac (for a project worked on from another Mac): read, keep, remove
        "dbstore" => crate::core::db::store::host_call(a)?,
        // Docker of this Mac, for a remote project's Docker panel and Claude
        "docker" => crate::core::docker::host_call(a)?,
        // files copied to, from and on this Mac for a project worked on from another Mac
        "fs" => crate::core::xfer::host_call(a)?,
        "tool_reply" => { tool_reply(a); json!(true) }
        // Claude Code on this machine (installed, version, signed in): the window's card for a project here
        // signed out here but a company key is set: sessions run on the key, nothing to sign in to
        // (0.17.0) its version, the latest one, how it updates here, and the mode its sessions start in
        "claude_info" => crate::core::claude_update::info().map(|i| i.to_json()).unwrap_or(json!(null)),
        "health" => { let h = crate::core::claude_health::check(); match h { crate::core::claude_health::Health::SignedOut { version } if company_key().is_some() => json!({"state": "ok", "version": version}), h => h.to_json() } }
        // what changed in a folder the other Mac shows (made, removed, renamed, written here — by anyone), after its last look
        "fs_changes" => { let root = s("root"); crate::core::fswatch::watch_guest(&root)?; crate::core::fswatch::drop_idle(std::time::Duration::from_secs(300)); let c = crate::core::fswatch::changes(&root, a["after"].as_u64().unwrap_or(0)); json!({"seq": c.seq, "paths": c.paths, "git": c.git, "all": c.all}) }
        "commit" => { let root = s("root"); crate::core::fsx::git(&root, &["add", "-A"])?; crate::core::fsx::git(&root, &["commit", "-m", &s("msg")])?; json!(true) }
        // (0.8.2) Search Everywhere ranked here: the device sends the query and gets the top rows (the list stays here,
        // kept up to date by this machine's watcher while someone searches)
        "find_rank" => { let root = s("root"); let _ = crate::core::fswatch::watch_guest(&root); crate::core::fswatch::drop_idle(std::time::Duration::from_secs(300));
            let ask: crate::core::findex::Ask = serde_json::from_value(a["ask"].clone()).unwrap_or_default(); crate::core::findex::rank(&root, crate::core::findex::Scope::from_args(a), &ask) }
        // (0.8.2) Find / Replace in Files run here, read page by page
        // (this machine's own callers; a device's calls are answered in `handle`, as that device)
        f if crate::core::lsp_edit::HOST_CALLS.contains(&f) => crate::core::lsp_edit::host_call("", f, a)?,
        f if crate::core::textfind::HOST_CALLS.contains(&f) => crate::core::textfind::host_call("", f, a)?,
        // (0.9.1) the editor's change bars, staging a change, blame; Local History; the project's snippets (done here)
        f if crate::core::gitlines::HOST_CALLS.contains(&f) => crate::core::gitlines::host_call(a)?,
        f if crate::core::localhistory::HOST_CALLS.contains(&f) => crate::core::localhistory::host_call(a)?,
        f if crate::core::snippets::HOST_CALLS.contains(&f) => crate::core::snippets::host_call(a)?,
        f if crate::core::projtasks::HOST_CALLS.contains(&f) => crate::core::projtasks::host_call(a)?,
        _ => return Err(format!("Tern on the other machine does not know \"{f}\" (update both to the same version)")),
    })
}

/// A program with plain pipes for a guest (a language server for its project).
#[allow(clippy::too_many_arguments)]
fn spawn_proc(inner: &Arc<Inner>, key: &str, tid: &str, bin: &str, args: &[String], cwd: &str, no: u64, tx: &mpsc::UnboundedSender<Msg>) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    // (a language server: the login shell's PATH, so a Node-script server finds node from nvm or brew)
    // (0.8.5: with the project's chosen runtimes first, Node for npm-based helpers)
    let path_env = if tid.starts_with("proc:lsp-") { crate::core::runtimes::path_with(cwd, &crate::core::lsp_recipes::login_path()) } else { crate::backend::extras::full_path() };
    // (Python's says in what it writes as errors when it has read the project: only those lines go to the guest)
    let tells = tid.starts_with("proc:lsp-py-");
    let mut child = Command::new(bin).args(args).current_dir(cwd).env("PATH", path_env).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(if tells { Stdio::piped() } else { Stdio::null() }).spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    let mut out = child.stdout.take().ok_or("no output")?;
    // a language server of the guest's project (`proc:lsp-<group>-…`): told about changes on this disk here, once
    // the guest has initialized it (it keeps hearing about them with no device connected)
    let group = tid.strip_prefix("proc:lsp-").and_then(|r| r.split('-').next()).and_then(|g| crate::core::lsp::groups().find(|x| *x == g));
    let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let stdin = child.stdin.take().map(|s| -> Box<dyn Write + Send> { if group.is_some() { Box::new(SeesInit(s, ready.clone())) } else { Box::new(s) } }).map(input);
    let tx_in = stdin.clone();
    inner.sess.lock().unwrap().insert(key.to_string(), HostSess { cwd: String::new(), busy: false, pid, stdin, pty: None, log: VecDeque::new(), next: 0, sinks: vec![(no, tx.clone())], done: false, rev: 0, mark: 0, waiting: vec![], last_writer: None, epoch: new_epoch(), convo: None, touched: vec![], bytes: 0, small_log: false, ended: None, acct: String::new() });
    // (after the session is there: the watching thread's first look asks whether it still runs)
    if let (Some(g), Some(tx_in)) = (group, tx_in) {
        let (inner3, key3, ready2) = (inner.clone(), key.to_string(), ready.clone());
        crate::core::lsp_files::watch_for_server(cwd.to_string(), g, move || inner3.sess.lock().unwrap().get(&key3).is_some_and(|s| s.pid == pid && !s.done),
            move |p| { if ready2.load(std::sync::atomic::Ordering::Relaxed) { let _ = tx_in.send(crate::core::lsp::frame(&serde_json::json!({"jsonrpc": "2.0", "method": "workspace/didChangeWatchedFiles", "params": p}))); } });
    }
    let (inner2, key2, tid2) = (inner.clone(), key.to_string(), tid.to_string());
    let push = move |ev: SessEv| {
        let mut m = inner2.sess.lock().unwrap();
        let Some(s) = m.get_mut(&key2).filter(|s| s.pid == pid) else { return };
        s.next += 1; let seq = s.next;
        if matches!(ev, SessEv::Exited(_)) { s.done = true; s.stdin = None; }
        fan_out(s, &tid2, seq, &ev, None);
        keep(s, seq, ev);
    };
    let push = Arc::new(push);
    if let Some(e) = child.stderr.take() { let push = push.clone(); std::thread::spawn(move || { use std::io::BufRead; let mut r = std::io::BufReader::new(e); let mut l = vec![];
        loop { l.clear(); match (&mut r).take(64 << 10).read_until(b'\n', &mut l) { Ok(n) if n > 0 => {} _ => return } let l = String::from_utf8_lossy(&l); if crate::core::lsp_state::reads_line(&l).is_some() { push(SessEv::Stderr(l.trim_end().to_string())); } } }); }
    std::thread::spawn(move || {
        use base64::Engine;
        let mut buf = [0u8; 32768];
        while let Ok(n) = out.read(&mut buf) { if n == 0 { break } push(SessEv::Bytes(base64::engine::general_purpose::STANDARD.encode(&buf[..n]))); }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        push(SessEv::Exited(code));
    });
    Ok(())
}

/// A language server's input that notices when the guest has initialized it (`"method":"initialized"`).
struct SeesInit(std::process::ChildStdin, Arc<std::sync::atomic::AtomicBool>);
impl Write for SeesInit {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if !self.1.load(std::sync::atomic::Ordering::Relaxed) && b.windows(22).any(|w| w == b"\"method\":\"initialized\"") { self.1.store(true, std::sync::atomic::Ordering::Relaxed); }
        self.0.write(b)
    }
    fn flush(&mut self) -> std::io::Result<()> { self.0.flush() }
}

/// This machine's own localhost (what a member may always reach: their projects' dev servers).
pub(crate) fn tunnel_local_only(host: &str) -> bool { matches!(host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase().as_str(), "localhost" | "127.0.0.1" | "::1" | "localhost.tern") }
/// An extra stream from a guest: connect to the address it names (on this Mac's network), then pass bytes both ways.
async fn tunnel_in(mut send: iroh::endpoint::SendStream, mut recv: iroh::endpoint::RecvStream, any: bool, inner: Arc<Inner>, guest: String) {
    let Ok(Msg::Tunnel { host, port }) = read_msg(&mut recv).await else { return };
    // (0.11.0) the activity log: an address reached through the server (once an hour per device and address)
    if !tunnel_local_only(&host) && any {
        static SEEN: Mutex<Option<HashMap<String, u64>>> = Mutex::new(None);
        let k = format!("{guest}|{host}:{port}"); let now = now_ms();
        let new = { let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_with(HashMap::new); let fresh = m.get(&k).is_none_or(|t| now > t + 3_600_000); if fresh { m.insert(k, now); } fresh };
        if new { let (i, g, t) = (inner.clone(), guest.clone(), format!("{host}:{port}")); std::thread::spawn(move || super::serverpeople::log(&i, &g, "network", &t)); }
    }
    if !any && !tunnel_local_only(&host) { let _ = write_msg(&mut send, &Msg::TunnelErr { why: "The owner of this machine has not let members use its network (Settings → Remote on that machine)".into() }).await; let _ = send.finish(); return }
    let tcp = match tokio::time::timeout(std::time::Duration::from_secs(10), tokio::net::TcpStream::connect((host.as_str(), port))).await {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => { let _ = write_msg(&mut send, &Msg::TunnelErr { why: e.to_string() }).await; let _ = send.finish(); return }
        Err(_) => { let _ = write_msg(&mut send, &Msg::TunnelErr { why: "no answer".into() }).await; let _ = send.finish(); return }
    };
    if write_msg(&mut send, &Msg::TunnelOk).await.is_err() { return }
    let (mut tr, mut tw) = tcp.into_split();
    let up = async { let _ = tokio::io::copy(&mut recv, &mut tw).await; let _ = tokio::io::AsyncWriteExt::shutdown(&mut tw).await; };
    let down = async { let _ = tokio::io::copy(&mut tr, &mut send).await; let _ = send.finish(); };
    tokio::join!(up, down);
}

#[cfg(test)]
mod limits_tests {
    /// (0.11.0) A machine about to restart for an update says when, so every device tells its person before.
    #[test]
    fn a_restart_for_an_update_is_said_before() {
        let at = super::now_ms() + 300_000;
        let v = super::super::rt().block_on(async { let (h, _, _) = a_host("restart-at").await; super::RESTART_AT.store(at, std::sync::atomic::Ordering::Relaxed); super::machine_load(&h.inner_arc()) });
        super::RESTART_AT.store(0, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(v["restart_at"].as_u64(), Some(at));
    }

    use super::*;
    fn sess(small: bool) -> HostSess { HostSess { cwd: String::new(), busy: false, pid: 0, stdin: None, pty: None, log: VecDeque::new(), next: 0, sinks: vec![], done: false, rev: 0, mark: 0, waiting: vec![], last_writer: None, epoch: new_epoch(), convo: None, touched: vec![], bytes: 0, small_log: small, ended: None, acct: String::new() } }
    #[test]
    fn logs_stay_within_their_bytes_and_tools_find_this_tern() {
        // one busy terminal: 200 MB of output keeps at most 64 MB (the newest), a language server 2 MB
        let mut s = sess(false);
        let chunk = "x".repeat(1024 * 1024);
        for i in 0..200 { keep(&mut s, i + 1, SessEv::Bytes(chunk.clone())); }
        assert!(s.bytes <= LOG_BYTES && s.bytes > LOG_BYTES / 2, "{}", s.bytes);
        assert_eq!(s.log.back().unwrap().0, 200, "the newest is kept");
        let mut l = sess(true);
        for i in 0..20 { keep(&mut l, i + 1, SessEv::Line(chunk.clone())); }
        assert!(l.bytes <= LOG_BYTES_PROC, "{}", l.bytes);
        keep(&mut l, 21, SessEv::Exited(0));
        assert!(l.ended.is_some());
        // the guest names the Mac app's place; this Tern puts its own program there (Linux, a test, Tern elsewhere)
        let args = vec!["--mcp-config".to_string(), format!("{{\"mcpServers\":{{\"tern-db\":{{\"command\":\"{MAC_APP_EXE}\",\"args\":[\"--db-mcp\"]}}}}}}"), "-p".into()];
        let out = with_exe(&args, "/opt/tern/bin/tern-server");
        assert!(out[1].contains("\"command\":\"/opt/tern/bin/tern-server\"") && !out[1].contains("/Applications"), "{}", out[1]);
        assert_eq!(out[2], "-p");
    }
    // ------------------------------------------------------------------ 0.6.0 review: Macs that are not let in
    async fn endpoint() -> iroh::Endpoint {
        iroh::Endpoint::builder(iroh::endpoint::presets::Minimal).secret_key(iroh::SecretKey::generate()).relay_mode(iroh::RelayMode::Disabled).alpns(vec![crate::core::remote::ALPN.to_vec()]).bind().await.unwrap()
    }
    fn local(ep: &iroh::Endpoint) -> iroh::EndpointAddr {
        let port = ep.bound_sockets().into_iter().find(|a| a.is_ipv4()).unwrap().port();
        iroh::EndpointAddr::from_parts(ep.id(), [iroh::TransportAddr::Ip(std::net::SocketAddr::from(([127, 0, 0, 1], port)))])
    }
    fn frame(v: serde_json::Value) -> Vec<u8> { let b = serde_json::to_vec(&v).unwrap(); let mut f = (b.len() as u32).to_be_bytes().to_vec(); f.extend(b); f }
    async fn a_host(name: &str) -> (Host, iroh::Endpoint, PathBuf) {
        let dir = std::env::temp_dir().join(format!("tern-host-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let hep = endpoint().await;
        let host = Host::start(hep.clone(), dir.clone(), "/usr/bin/false".into(), "Home Mac".into(), |_| {});
        host.update(|c| c.enabled = true);
        (host, hep, dir)
    }

    /// Review finding (memory, before trust): anyone who has the ID can connect with a new key each time. Such a Mac is
    /// refused, and must leave nothing behind on this one. Today each one leaves its Hello's `caps` (up to 16 KB of
    /// words) in `peer_caps`, which is never read and never emptied: memory grows with every knock, for as long as
    /// Tern runs. Fix: keep a guest's caps only once it is let in (with its connection, removed when it leaves).
    #[test]
    fn a_mac_that_is_not_let_in_leaves_nothing_behind() {
        crate::core::remote::rt().block_on(async {
            let (host, hep, dir) = a_host("strangers").await;
            for _ in 0..20 {
                let g = endpoint().await;
                let conn = g.connect(local(&hep), crate::core::remote::ALPN).await.unwrap();
                let (mut s, mut r) = conn.open_bi().await.unwrap();
                // refused at once (another protocol version); the same happens after a wrong password or "Not allowed"
                s.write_all(&frame(serde_json::json!({"t": "Hello", "name": "x", "version": 99, "proof": null, "caps": vec!["c"; 3000]}))).await.unwrap();
                assert!(matches!(read_msg(&mut r).await, Ok(Msg::Denied { .. })));
                conn.close(0u32.into(), b"bye"); g.close().await;
            }
            let kept = host.inner.peer_caps.lock().unwrap().len();
            let _ = std::fs::remove_dir_all(&dir);
            assert_eq!(kept, 0, "{kept} Macs that were refused are still remembered (about 100 KB each here)");
        });
    }

    /// The door: 8 Macs that are not trusted may knock at once, the next is told to try again, and when the 8 run out
    /// of time (they said nothing) the door is free again: no place is lost to a Mac that went silent or away.
    /// Run alone (the count is one for the whole program, so it would turn away other tests' Macs):
    /// cargo test only_a_few_strangers_knock_at_once -- --ignored
    #[test]
    #[ignore = "run alone: fills the door for a second, which other remote tests in the same run would feel"]
    fn only_a_few_strangers_knock_at_once_and_the_door_frees_up() {
        crate::core::remote::rt().block_on(async {
            let (_host, hep, dir) = a_host("door").await;
            let hello = frame(serde_json::json!({"t": "Hello", "name": "Late Mac", "version": VERSION, "proof": null}));
            let mut eps = vec![]; for _ in 0..KNOCKING_MAX + 2 { eps.push(endpoint().await); }
            let at = local(&hep);
            // 8 that start a message and never finish it
            let held: Vec<_> = futures::future::join_all(eps[..KNOCKING_MAX].iter().map(|g| { let at = at.clone(); async move {
                let conn = g.connect(at, crate::core::remote::ALPN).await.unwrap();
                let (mut s, r) = conn.open_bi().await.unwrap(); s.write_all(&[0, 0]).await.unwrap(); (conn, s, r)
            } })).await;
            let t = std::time::Instant::now();
            while KNOCKING.load(Ordering::Relaxed) < KNOCKING_MAX { assert!(t.elapsed() < HELLO_WAIT, "all 8 are at the door: {}", KNOCKING.load(Ordering::Relaxed)); tokio::time::sleep(std::time::Duration::from_millis(5)).await; }
            // the ninth
            let c9 = eps[KNOCKING_MAX].connect(at.clone(), crate::core::remote::ALPN).await.unwrap();
            let (mut s9, mut r9) = c9.open_bi().await.unwrap(); s9.write_all(&hello).await.unwrap();
            match read_msg(&mut r9).await { Ok(Msg::Denied { why }) => assert!(why.starts_with("Busy"), "{why}"), o => panic!("the ninth was not turned away: {o:?}") }
            assert_eq!(KNOCKING.load(Ordering::Relaxed), KNOCKING_MAX, "the one turned away takes no place");
            // half of them go away without a word: their places are free at once, not after the time limit
            let t = std::time::Instant::now();
            for (conn, _, _) in held.iter().take(KNOCKING_MAX / 2) { conn.close(0u32.into(), b"gone"); }
            while KNOCKING.load(Ordering::Relaxed) > KNOCKING_MAX / 2 { assert!(t.elapsed() < HELLO_WAIT / 2, "a Mac that left still holds its place: {}", KNOCKING.load(Ordering::Relaxed)); tokio::time::sleep(std::time::Duration::from_millis(5)).await; }
            // the others run out of time: every place is free again
            let t = std::time::Instant::now();
            while KNOCKING.load(Ordering::Relaxed) > 0 { assert!(t.elapsed() < HELLO_WAIT * 3, "places never came back: {}", KNOCKING.load(Ordering::Relaxed)); tokio::time::sleep(std::time::Duration::from_millis(20)).await; }
            let c10 = eps[KNOCKING_MAX + 1].connect(at, crate::core::remote::ALPN).await.unwrap();
            let (mut s10, mut r10) = c10.open_bi().await.unwrap(); s10.write_all(&hello).await.unwrap();
            assert!(matches!(read_msg(&mut r10).await, Ok(Msg::Challenge { .. })), "the next Mac is heard");
            // the silent ones were closed by this Mac, not kept
            for (conn, _, _) in held.iter().skip(KNOCKING_MAX / 2) { assert!(tokio::time::timeout(std::time::Duration::from_secs(8), conn.closed()).await.is_ok(), "a silent Mac is closed"); }
            let _ = std::fs::remove_dir_all(&dir);
        });
    }
}

// ---------------------------------------------------------------------- recheck of 0.6.0 (plans/review-0.6.0-recheck.md)
#[cfg(test)]
mod recheck_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;
    fn dir(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-recheck-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); std::fs::canonicalize(&d).unwrap() }

    /// Recheck (fine): what a save through `write_whole` keeps: the file's mode, a link (written through), the
    /// name's case on a file system that ignores case; no temporary file is left.
    #[test]
    fn a_whole_write_keeps_mode_links_and_the_names_case() {
        let d = dir("whole");
        let f = d.join("run.sh"); std::fs::write(&f, "#!/bin/sh\n").unwrap(); std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o750)).unwrap();
        write_whole(&f.to_string_lossy(), "#!/bin/sh\necho\n").unwrap();
        assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o7777, 0o750, "the mode is kept");
        let real = d.join("real.txt"); std::fs::write(&real, "a").unwrap(); let ln = d.join("ln.txt"); std::os::unix::fs::symlink(&real, &ln).unwrap();
        write_whole(&ln.to_string_lossy(), "b").unwrap();
        assert!(std::fs::symlink_metadata(&ln).unwrap().file_type().is_symlink() && std::fs::read_to_string(&real).unwrap() == "b", "a link is written through, not replaced");
        std::fs::write(d.join("app.txt"), "x").unwrap();
        write_whole(&d.join("App.TXT").to_string_lossy(), "y").unwrap();
        let names: Vec<String> = std::fs::read_dir(&d).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        // (on a file system that tells case apart this makes a second file, as a plain write does)
        assert!(names.contains(&"app.txt".to_string()) && std::fs::read_to_string(d.join("App.TXT")).unwrap() == "y", "{names:?}");
        assert!(!names.iter().any(|n| n.ends_with(".tern-save")), "no temporary file is left: {names:?}");
        // a missing file with a base is refused before any write; without a base it is made, with its folders
        assert_eq!(may_write(&d.join("gone.txt").to_string_lossy(), "x", Some(&crate::core::remote::proto::text_hash("old"))), Err("conflict gone".into()));
        assert_eq!(may_write(&d.join("gone.txt").to_string_lossy(), "x", None), Ok(()));
        assert_eq!(may_write(&d.join("gone.txt").to_string_lossy(), "x", Some("a-hash-of-a-later-kind")), Ok(()), "a base this Tern cannot read is not checked");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// Recheck N3: `write_whole` writes a temporary file next to the file and renames it over it. Where the plain
    /// write of 0.5.13 (and of a local save in this Tern) works, this now fails or acts differently:
    /// - a file the user may write in a folder they may not (a config file in a root-owned folder, a mounted file):
    ///   "Permission denied", the file cannot be saved from the other machine any more;
    /// - a file with a second hard link (pnpm's store, a backup made with `cp -l`): the link is cut, the other name
    ///   keeps the old text;
    /// - a read-only file (chmod 444, locked on purpose): replaced with no word, where a local save says
    ///   "Permission denied";
    /// - the file is a new file each time (new inode): a file mounted alone into a Docker container keeps the old
    ///   text in the container, extended attributes (Finder tags) are gone.
    /// Fix: write in place when the temporary file cannot be made, when the file has more than one link or is not
    /// writable (then report the error as before); or write in place always, under the lock, and let Read take the
    /// lock too.
    #[test]
    fn a_whole_write_saves_what_a_plain_write_saves() {
        use std::os::unix::fs::MetadataExt;
        let d = dir("whole-plain");
        let mut wrong = vec![];
        let ro = d.join("ro"); std::fs::create_dir_all(&ro).unwrap(); let rf = ro.join("conf.ini"); std::fs::write(&rf, "a=1\n").unwrap();
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o555)).unwrap();
        let (whole, plain) = (write_whole(&rf.to_string_lossy(), "a=2\n"), std::fs::write(&rf, "a=3\n"));
        std::fs::set_permissions(&ro, std::fs::Permissions::from_mode(0o755)).unwrap();
        if whole.is_err() && plain.is_ok() { wrong.push(format!("a writable file in a folder that is not: {whole:?} (a plain write works)")); }
        let a = d.join("a.txt"); std::fs::write(&a, "one").unwrap(); let b = d.join("b.txt"); std::fs::hard_link(&a, &b).unwrap();
        write_whole(&a.to_string_lossy(), "two").unwrap();
        if std::fs::read_to_string(&b).unwrap() != "two" { wrong.push("a file with two names: the other name keeps the old text (the link is cut)".into()); }
        let rof = d.join("locked.txt"); std::fs::write(&rof, "a").unwrap(); std::fs::set_permissions(&rof, std::fs::Permissions::from_mode(0o444)).unwrap();
        if write_whole(&rof.to_string_lossy(), "b").is_ok() && std::fs::write(&rof, "c").is_err() { wrong.push("a read-only file is replaced with no word (a plain write is refused)".into()); }
        let i = d.join("i.txt"); std::fs::write(&i, "a").unwrap(); let before = std::fs::metadata(&i).unwrap().ino(); write_whole(&i.to_string_lossy(), "b").unwrap();
        if before != std::fs::metadata(&i).unwrap().ino() { wrong.push("the file is another file afterwards (new inode: a file mounted alone into a container, tags and other extended attributes)".into()); }
        let long = d.join(format!("{}.txt", "n".repeat(249))); std::fs::write(&long, "a").unwrap();
        if let Err(e) = write_whole(&long.to_string_lossy(), "b") { wrong.push(format!("a file with a very long name: {e}")); }
        let _ = std::fs::remove_dir_all(&d);
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// Recheck N4: the link is lost while a save is on its way, after the other machine got it. That machine writes
    /// it; this Tern never hears the answer, so its base stays the text before. The user types on; the next save is
    /// refused as "changed on the other machine", though the only change there is the user's own last save.
    /// (The refusal already says what is there now: "conflict <hash>". Fix: remember the hash of the last text sent
    /// for each file; a refusal with that hash is this Tern's own save: take it as the base and send again.)
    #[test]
    fn my_own_save_that_arrived_before_the_link_dropped_is_not_a_change_there() {
        use crate::core::remote::{self, testkit, RemoteUi};
        let _g = testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = testkit::home("lostack", "/usr/bin/false");
        let d = home.dir.join("proj"); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("app.txt"); std::fs::write(&f, "v1\n").unwrap();
        let path = remote::join(&home.id, &f.to_string_lossy());
        remote::seen(&path, "v1\n");
        remote::read_async(&path);
        let t = std::time::Instant::now(); let mut ok = false;
        while !ok && t.elapsed().as_secs() < 10 { ok = remote::take_ui().iter().any(|e| matches!(e, RemoteUi::File { text: Ok(_), .. })); std::thread::sleep(std::time::Duration::from_millis(10)); }
        assert!(ok, "connected");
        // the save reaches the other machine, which is slow to write it; the link drops before the answer
        let lk = file_lock(&f.to_string_lossy()); let hold = lk.lock().unwrap_or_else(|e| e.into_inner());
        remote::write_async(&path, "typed\n");
        std::thread::sleep(std::time::Duration::from_millis(150));
        home.host.disconnect_all();
        let t = std::time::Instant::now(); let mut heard = None;
        while heard.is_none() && t.elapsed().as_secs() < 10 { for e in remote::take_ui() { if let RemoteUi::Saved { err, .. } = e { heard = err; } } std::thread::sleep(std::time::Duration::from_millis(5)); }
        assert_eq!(heard.as_deref(), Some("waiting"), "a save cut off by a lost link waits (it is not dropped)");
        drop(hold);
        let t = std::time::Instant::now();
        while std::fs::read_to_string(&f).unwrap() != "typed\n" { assert!(t.elapsed().as_secs() < 5, "the other machine wrote what it had received"); std::thread::sleep(std::time::Duration::from_millis(5)); }
        // the user types on; auto-save sends the next text (the link is back within a second or two)
        remote::write_async(&path, "typed more\n");
        let t = std::time::Instant::now(); let mut evs = vec![];
        while t.elapsed().as_secs() < 8 && std::fs::read_to_string(&f).unwrap() != "typed more\n" && !evs.iter().any(|e| matches!(e, RemoteUi::Saved { err: Some(e), .. } if e == "conflict")) { evs.extend(remote::take_ui()); std::thread::sleep(std::time::Duration::from_millis(20)); }
        let now = std::fs::read_to_string(&f).unwrap();
        let asked = evs.iter().filter(|e| matches!(e, RemoteUi::Saved { err: Some(e), .. } if e == "conflict")).count();
        remote::drop_link(&home.id); let _ = remote::take_ui(); let _ = std::fs::remove_dir_all(&home.dir);
        assert!(asked == 0 && now == "typed more\n", "{asked} question(s) \"changed on the other machine\" about the user's own save; the file has {now:?}");
    }
}

/// Review 0.6.4: what the review's tests need to reach inside a host (tests only).
#[cfg(test)]
pub mod review_064_kit {
    /// A tab the machine opened that ended more than a day ago, as `forget_ended` sees it.
    pub fn age_tab(h: &super::Host, tid: &str) {
        if let Some(s) = h.inner.sess.lock().unwrap().get_mut(&super::srv_key(tid)) { s.ended = Some(std::time::SystemTime::now() - std::time::Duration::from_secs(25 * 3600)); }
    }
    /// How many tabs the machine keeps, and how many of them still run.
    pub fn tabs(h: &super::Host) -> (usize, usize) {
        let tabs = h.inner.tabs.lock().unwrap().clone(); let m = h.inner.sess.lock().unwrap();
        (tabs.len(), tabs.iter().filter(|t| m.get(&super::srv_key(&t.tid)).is_some_and(|s| !s.done)).count())
    }
}

/// (0.9.6) A member reaches only the machine's own localhost unless the owner lets members use its network.
#[cfg(test)]
mod net_members_tests {
    #[test]
    fn only_the_machines_own_localhost_is_always_open() {
        for h in ["localhost", "127.0.0.1", "::1", "[::1]", "LOCALHOST", "localhost.tern"] { assert!(super::tunnel_local_only(h), "{h}"); }
        for h in ["10.0.0.5", "db.internal", "api.anthropic.com", "localhost.evil.com", "127.0.0.2"] { assert!(!super::tunnel_local_only(h), "{h}"); }
    }
}
