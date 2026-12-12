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
}

/// How long a question waits for an answer.
const ASK_WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 2 } else { 120 });
/// Output kept per session for a guest that is away (the oldest goes first): at most this many events and bytes.
const LOG_MAX: usize = 50_000;
const LOG_BYTES: usize = 64 * 1024 * 1024;
/// A program's output with no one to replay it to for long (a language server): a small tail only.
const LOG_BYTES_PROC: usize = 2 * 1024 * 1024;
/// Ended sessions and terminals are forgotten after this long.
const ENDED_KEEP: std::time::Duration = std::time::Duration::from_secs(24 * 3600);
/// A peer has this long to say who it is and prove its password (asking the user here is not counted).
const HELLO_WAIT: std::time::Duration = std::time::Duration::from_secs(if cfg!(test) { 1 } else { 10 });
/// Peers not let in yet, at once (more are refused until those finish).
const KNOCKING_MAX: usize = 8;
static KNOCKING: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn ev_size(ev: &SessEv) -> usize { match ev { SessEv::Line(l) | SessEv::Stderr(l) | SessEv::Bytes(l) => l.len() + 16, SessEv::Exited(_) => 16 } }
/// Keep an event for a guest that comes back, within the session's limits.
fn keep(s: &mut HostSess, seq: u64, ev: SessEv) {
    s.bytes += ev_size(&ev);
    if matches!(ev, SessEv::Exited(_)) { s.ended = Some(std::time::Instant::now()); }
    s.log.push_back((seq, ev));
    let cap = if s.small_log { LOG_BYTES_PROC } else { LOG_BYTES };
    while s.log.len() > LOG_MAX || (s.bytes > cap && s.log.len() > 1) { if let Some((_, e)) = s.log.pop_front() { s.bytes = s.bytes.saturating_sub(ev_size(&e)); } }
}
/// Forget sessions and terminals that ended long ago.
fn forget_ended(inner: &Inner) { inner.sess.lock().unwrap().retain(|_, s| !s.done || s.ended.is_none_or(|t| t.elapsed() < ENDED_KEEP)); }
/// This Tern's own program, for Claude's Tern tools started here (a guest names the Mac app's usual place).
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
fn input(mut w: Box<dyn Write + Send>) -> std::sync::mpsc::Sender<Vec<u8>> {
    let (tx, rx) = std::sync::mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || { while let Ok(b) = rx.recv() { if w.write_all(&b).and_then(|_| w.flush()).is_err() { break } } });
    tx
}
struct HostSess { /** a guest's Claude is in a turn (a message sent, no result yet) */ busy: bool, pid: u32, stdin: Option<std::sync::mpsc::Sender<Vec<u8>>>, pty: Option<Box<dyn portable_pty::MasterPty + Send>>, log: VecDeque<(u64, SessEv)>, next: u64, sink: Option<(u64, mpsc::UnboundedSender<Msg>)>, done: bool, /** bytes kept in `log` */ bytes: usize, /** keep only a small tail (language servers) */ small_log: bool, ended: Option<std::time::Instant> }

pub struct Inner {
    dir: PathBuf,
    cfg: Mutex<HostCfg>,
    ui: Box<dyn Fn(HostEv) + Send + Sync>,
    asks: Mutex<HashMap<u64, oneshot::Sender<bool>>>,
    next: AtomicU64,
    sess: Mutex<HashMap<String, HostSess>>,
    claude: String,
    name: String,
    me: String,
    /// connection number → (guest name, guest ID, closer)
    guests: Mutex<HashMap<u64, (String, String, iroh::endpoint::Connection)>>,
    /// what each guest's Tern can do (its Hello's caps; empty from older Terns)
    peer_caps: Mutex<HashMap<String, Vec<String>>>,
}

#[derive(Clone)]
pub struct Host { pub inner: Arc<Inner>, ep: iroh::Endpoint }

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }

impl Host {
    /// Serve on this endpoint (its ALPN list must include ALPN while access is on).
    pub fn start(ep: iroh::Endpoint, dir: PathBuf, claude: String, name: String, ui: impl Fn(HostEv) + Send + Sync + 'static) -> Host {
        let cfg = HostCfg::load_in(&dir);
        let inner = Arc::new(Inner { dir, cfg: Mutex::new(cfg), ui: Box::new(ui), asks: Default::default(), next: AtomicU64::new(1), sess: Default::default(), claude, name, me: ep.id().to_string(), guests: Default::default(), peer_caps: Default::default() });
        let h = Host { inner, ep };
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
    pub fn update(&self, f: impl FnOnce(&mut HostCfg)) { let mut c = self.inner.cfg.lock().unwrap(); f(&mut c); c.save_in(&self.inner.dir); }
    /// Answer a Mac that asked to come in.
    pub fn answer(&self, ask: u64, allow: bool) { if let Some(tx) = self.inner.asks.lock().unwrap().remove(&ask) { let _ = tx.send(allow); } }
    /// Who is connected now: (name, ID).
    pub fn guests(&self) -> Vec<(String, String)> { self.inner.guests.lock().unwrap().values().map(|(n, i, _)| (n.clone(), i.clone())).collect() }
    /// Remove a trusted Mac and disconnect it now.
    pub fn remove(&self, id: &str) {
        self.update(|c| c.trusted.retain(|t| t.id != id));
        for (_, (_, gid, conn)) in self.inner.guests.lock().unwrap().iter() { if gid == id { conn.close(1u32.into(), b"removed"); } }
    }
    /// A guest's Claude is in a turn here (an update waits for it).
    pub fn busy(&self) -> bool { self.inner.sess.lock().unwrap().values().any(|s| s.busy && !s.done) }
    /// Disconnect everyone (access turned off, or a new ID).
    pub fn disconnect_all(&self) { for (_, (_, _, conn)) in self.inner.guests.lock().unwrap().iter() { conn.close(2u32.into(), b"off"); } }
}

async fn serve(inner: Arc<Inner>, conn: iroh::endpoint::Connection) {
    let guest = conn.remote_id().to_string();
    // a peer that opens no stream (or says nothing) is closed after the hello time
    let Ok(Ok((mut send, mut recv))) = tokio::time::timeout(HELLO_WAIT, conn.accept_bi()).await else { conn.close(3u32.into(), b"no hello"); return };
    let name = match let_in(&inner, &guest, &mut send, &mut recv).await { Some(n) => n, None => { let _ = send.finish(); let _ = tokio::time::timeout(std::time::Duration::from_secs(5), conn.closed()).await; conn.close(4u32.into(), b"not let in"); return } };
    let no = inner.next.fetch_add(1, Ordering::Relaxed);
    inner.guests.lock().unwrap().insert(no, (name.clone(), guest.clone(), conn.clone()));
    (inner.ui)(HostEv::Joined { name: name.clone(), id: guest.clone() });
    // extra streams: pages loaded through this Mac (only for a Mac that was let in, like everything else here)
    let c2 = conn.clone();
    let tunnels = tokio::spawn(async move { while let Ok((s, r)) = c2.accept_bi().await { tokio::spawn(tunnel_in(s, r)); } });
    // one writer: replies and session output go out in order
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    let writer = tokio::spawn(async move { while let Some(m) = rx.recv().await { if write_msg(&mut send, &m).await.is_err() { break } } });
    while let Ok(got) = read_any(&mut recv, MAX_MSG).await {
        // a request from a newer Tern: answered, and the link stays up
        let m = match got { Got::Msg(m) => m, Got::Unknown { kind, id } => { if let Some(id) = id { let _ = tx.send(Msg::Resp { id, ok: None, err: Some(format!("Tern here does not know \"{kind}\" (update it to the same version)")) }); } continue } };
        let Msg::Req { id, op } = m else { continue };
        let (inner, tx, guest) = (inner.clone(), tx.clone(), guest.clone());
        tokio::spawn(async move {
            let r = handle(&inner, &guest, no, &tx, op).await;
            let _ = tx.send(match r { Ok(v) => Msg::Resp { id, ok: Some(v), err: None }, Err(e) => Msg::Resp { id, ok: None, err: Some(e) } });
        });
    }
    // gone: its sessions keep running, their output is kept for when it comes back
    for s in inner.sess.lock().unwrap().values_mut() { if s.sink.as_ref().is_some_and(|(n, _)| *n == no) { s.sink = None; } }
    inner.guests.lock().unwrap().remove(&no);
    writer.abort(); tunnels.abort();
    (inner.ui)(HostEv::Left { name, id: guest });
}

/// The door: trusted Macs come in, a right password comes in (and is trusted from then on), anyone else is asked about.
async fn let_in(inner: &Arc<Inner>, guest: &str, send: &mut iroh::endpoint::SendStream, recv: &mut iroh::endpoint::RecvStream) -> Option<String> {
    // a peer that is not trusted yet: a few at once, a short time, small messages
    let trusted = inner.cfg.lock().unwrap().is_trusted(guest);
    struct Knock(bool);
    impl Drop for Knock { fn drop(&mut self) { if self.0 { KNOCKING.fetch_sub(1, Ordering::Relaxed); } } }
    let _k = if trusted { Knock(false) } else {
        if KNOCKING.fetch_add(1, Ordering::Relaxed) >= KNOCKING_MAX { KNOCKING.fetch_sub(1, Ordering::Relaxed); let _ = write_msg(send, &Msg::Denied { why: "Busy with other connections. Try again in a moment.".into() }).await; return None }
        Knock(true)
    };
    let Ok(Ok(Msg::Hello { name, version, caps, .. })) = tokio::time::timeout(HELLO_WAIT, read_msg_max(recv, MAX_PRE)).await else { return None };
    inner.peer_caps.lock().unwrap().insert(guest.to_string(), caps);
    let name: String = name.chars().take(80).collect();
    if version != VERSION { let _ = write_msg(send, &Msg::Denied { why: format!("The other Mac has a different Tern (protocol {version}, here {VERSION}). Update both to the same version.") }).await; return None }
    let welcome = |home: String| Msg::Welcome { home, name: inner.name.clone(), version: crate::core::update::current().to_string(), caps: super::proto::caps() };
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    if inner.cfg.lock().unwrap().is_trusted(guest) {
        inner.cfg.lock().unwrap().trust(guest, &name, now_ms()); inner.cfg.lock().unwrap().save_in(&inner.dir);
        write_msg(send, &welcome(home)).await.ok()?; return Some(name)
    }
    let nonce = auth::random_hex(16);
    let pw = inner.cfg.lock().unwrap().pw_hash();
    write_msg(send, &Msg::Challenge { host: inner.name.clone(), nonce: nonce.clone(), salt: pw.as_ref().map(|p| p.0.clone()), version: VERSION }).await.ok()?;
    let Ok(Ok(Msg::Hello { proof, .. })) = tokio::time::timeout(HELLO_WAIT, read_msg_max(recv, MAX_PRE)).await else { return None };
    if let (Some(proof), Some((_, hash))) = (proof, pw) {
        let now = now_ms();
        let locked = inner.cfg.lock().unwrap().guard.locked(now);
        if let Some(ms) = locked { let _ = write_msg(send, &Msg::Denied { why: format!("Too many wrong passwords: the password works again in {} min. You can connect without it and be let in on the other Mac.", ms.div_ceil(60_000)) }).await; return None }
        if auth::check(&hash, &nonce, guest, &inner.me, &proof) {
            { let mut c = inner.cfg.lock().unwrap(); c.guard.ok(); c.trust(guest, &name, now); c.save_in(&inner.dir); }
            write_msg(send, &welcome(home)).await.ok()?; return Some(name)
        }
        let lock = { let mut c = inner.cfg.lock().unwrap(); let l = c.guard.fail(now); c.save_in(&inner.dir); l };
        (inner.ui)(HostEv::WrongPassword { name: name.clone(), locked_min: lock.map(|ms| ms / 60_000) });
        let _ = write_msg(send, &Msg::Denied { why: match lock { Some(ms) => format!("Wrong password. Too many tries: the password works again in {} min.", ms / 60_000), None => "Wrong password.".into() } }).await;
        return None
    }
    // no password given: ask (one question at a time, so nobody can flood the screen)
    if !inner.asks.lock().unwrap().is_empty() { let _ = write_msg(send, &Msg::Denied { why: "The other Mac is answering another request. Try again in a moment.".into() }).await; return None }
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
        { let mut c = inner.cfg.lock().unwrap(); c.trust(guest, &name, now_ms()); c.save_in(&inner.dir); }
        write_msg(send, &welcome(home)).await.ok()?; Some(name)
    } else { let _ = write_msg(send, &Msg::Denied { why: if timed_out { "Nobody clicked Allow on the other Mac within 2 minutes. Try again, or connect with its password.".into() } else { "Not allowed on the other Mac.".into() } }).await; None }
}

fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> impl std::future::Future<Output = Result<T, String>> {
    async move { tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())? }
}

async fn handle(inner: &Arc<Inner>, guest: &str, no: u64, tx: &mpsc::UnboundedSender<Msg>, op: Op) -> Result<serde_json::Value, String> {
    use crate::core::fsx;
    use serde_json::json;
    Ok(match op {
        Op::Ping => json!("pong"),
        Op::ListDir { path } => { let v = blocking(move || fsx::list_dir(std::path::Path::new(&path))).await?; json!(v.into_iter().map(|e| json!([e.name, e.path, e.is_dir])).collect::<Vec<_>>()) }
        Op::Read { path } => json!(blocking(move || fsx::read_file(std::path::Path::new(&path))).await?),
        Op::Write { path, text, base } => { blocking(move || {
            // changed here since the writer last saw it (Claude, a terminal, someone else): not overwritten
            if let Some(b) = base { if let Ok(now) = std::fs::read_to_string(&path) { let h = super::proto::text_hash(&now); if h != b && h != super::proto::text_hash(&text) { return Err(format!("conflict {h}")) } } }
            fsx::write_file(&path, &text)
        }).await?; json!(true) }
        Op::GitStatus { root } => json!(blocking(move || Ok(fsx::git_status(&root))).await?),
        Op::GitBranch { root } => json!(blocking(move || Ok(fsx::git_branch(&root))).await?),
        Op::GitShowHead { root, path } => json!(blocking(move || Ok(fsx::git_show_head(&root, &path))).await?),
        Op::Patch { root, a, b } => json!(blocking(move || Ok(match a { Some(a) => crate::ui::review::patch_for(&root, Some(&crate::ui::review::ReviewReq { title: String::new(), cwd: root.clone(), a, b, files: vec![], wt_sid: None })), None => crate::ui::review::patch_for(&root, None) })).await?),
        Op::Review { root, act, file, a, b, modified } => json!(blocking(move || if act == "revert" { crate::ui::review::revert_lines(&root, &file, a, b, modified).map(|n| format!("Reverted {n} change{}", if n == 1 { "" } else { "s" })) } else { crate::ui::review::file_act(&root, &file, &act) }).await?),
        Op::Start { sid, args, cwd, model } => {
            let key = format!("{guest}/{sid}");
            let running = inner.sess.lock().unwrap().get(&key).is_some_and(|s| !s.done);
            if running { if let Some(s) = inner.sess.lock().unwrap().get_mut(&key) { s.sink = Some((no, tx.clone())); } return Ok(json!("attached")) }
            spawn_claude(inner, &key, &sid, &args, &cwd, &model, no, tx)?;
            json!("started")
        }
        Op::Send { sid, line } => {
            let key = format!("{guest}/{sid}");
            let mut m = inner.sess.lock().unwrap();
            let s = m.get_mut(&key).filter(|s| !s.done).ok_or("not-running")?;
            if line.contains("\"type\":\"user\"") { s.busy = true; }
            let mut b = line.into_bytes(); b.push(b'\n');
            s.stdin.as_ref().ok_or("not-running")?.send(b).map_err(|_| "not-running".to_string())?;
            json!(true)
        }
        // update this Tern (asked from the other Mac): the window does it, after Claude is done here
        Op::Call { f, .. } if f == "update" => {
            if crate::core::update::running_app().is_none() { return Err("The other Mac runs a development build of Tern: it cannot update itself".into()) }
            let name = inner.guests.lock().unwrap().get(&no).map(|g| g.0.clone()).unwrap_or_default();
            (inner.ui)(HostEv::UpdateWanted { name }); json!("started")
        }
        Op::Call { f, args } => { let g = guest.to_string(); let _ = g; blocking(move || call(&f, &args)).await? }
        Op::PtyOpen { tid, cwd, cmd, rows, cols, task_env, java_home, android_home } => {
            let key = format!("{guest}/{tid}");
            let running = inner.sess.lock().unwrap().get(&key).is_some_and(|s| !s.done);
            if running { if let Some(s) = inner.sess.lock().unwrap().get_mut(&key) { s.sink = Some((no, tx.clone())); } return Ok(json!("attached")) }
            spawn_pty(inner, &key, &tid, &cwd, cmd.as_deref(), rows, cols, task_env.then_some((java_home.as_str(), android_home.as_str())), no, tx)?;
            json!("started")
        }
        Op::ProcOpen { tid, bin, args, cwd } => {
            let key = format!("{guest}/{tid}");
            spawn_proc(inner, &key, &tid, &bin, &args, &cwd, no, tx)?;
            if let Some(x) = inner.sess.lock().unwrap().get_mut(&key) { x.small_log = true; }
            json!("started")
        }
        Op::PtyIn { tid, data } => {
            use base64::Engine;
            let b = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())?;
            let key = format!("{guest}/{tid}");
            let mut m = inner.sess.lock().unwrap();
            let s = m.get_mut(&key).filter(|s| !s.done).ok_or("not-running")?;
            s.stdin.as_ref().ok_or("not-running")?.send(b).map_err(|_| "not-running".to_string())?;
            json!(true)
        }
        Op::PtyResize { tid, rows, cols } => {
            let key = format!("{guest}/{tid}");
            if let Some(p) = inner.sess.lock().unwrap().get(&key).and_then(|s| s.pty.as_ref()) { let _ = p.resize(portable_pty::PtySize { rows, cols, pixel_width: 0, pixel_height: 0 }); }
            json!(true)
        }
        Op::Stop { sid } => {
            let key = format!("{guest}/{sid}");
            if let Some(mut s) = inner.sess.lock().unwrap().remove(&key) { s.stdin.take(); if !s.done { let _ = std::process::Command::new("kill").arg(s.pid.to_string()).stderr(std::process::Stdio::null()).status(); } }
            json!(true)
        }
        Op::Attach { sid, after } => {
            let key = format!("{guest}/{sid}");
            let mut m = inner.sess.lock().unwrap();
            let s = m.get_mut(&key).ok_or("gone")?;
            for (seq, ev) in s.log.iter().filter(|(q, _)| *q > after) { let _ = tx.send(Msg::Ev { sid: sid.clone(), seq: *seq, ev: ev.clone() }); }
            s.sink = Some((no, tx.clone()));
            json!(s.next)
        }
    })
}

// ---------------------------------------------------------------- Tern's tools of a session started from the other Mac
type Sink = Arc<dyn Fn(SessEv) + Send + Sync>;
static SINKS: Mutex<Option<HashMap<String, (u32, Sink)>>> = Mutex::new(None);
static ASKS: Mutex<Option<HashMap<u64, oneshot::Sender<Result<String, String>>>>> = Mutex::new(None);
static ASK_NEXT: AtomicU64 = AtomicU64::new(1);
/// The first word of a line that is a question for the window of the Mac that started the session (never Claude output).
pub const ASK_LINE: &str = "{\"type\":\"tern_ask\"";
/// A session Claude runs in here for another Mac.
pub fn hosted(sid: &str) -> bool { !sid.is_empty() && SINKS.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(sid)) }
/// Ask the window of the Mac that started the session `sid` (its web panel, terminals, editor): the question goes with
/// the session's output, the answer comes back as the call "tool_reply".
pub async fn ask_guest(sid: &str, tool: &str, args: &serde_json::Value, secs: u64) -> Result<String, String> {
    let sink = SINKS.lock().unwrap().as_ref().and_then(|m| m.get(sid).map(|x| x.1.clone())).ok_or("This session is not connected to a Tern window")?;
    let n = ASK_NEXT.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    ASKS.lock().unwrap().get_or_insert_with(HashMap::new).insert(n, tx);
    sink(SessEv::Line(serde_json::json!({"type": "tern_ask", "n": n, "tool": tool, "args": args}).to_string()));
    match tokio::time::timeout(std::time::Duration::from_secs(secs), rx).await {
        Ok(Ok(r)) => r,
        _ => { ASKS.lock().unwrap().as_mut().map(|m| m.remove(&n)); Err("The Tern window that started this session did not answer (is it open and connected?)".into()) }
    }
}
fn tool_reply(a: &serde_json::Value) {
    let n = a["n"].as_u64().unwrap_or(0);
    let r = match a["err"].as_str() { Some(e) => Err(e.to_string()), None => Ok(a["ok"].as_str().unwrap_or("").to_string()) };
    if let Some(tx) = ASKS.lock().unwrap().as_mut().and_then(|m| m.remove(&n)) { let _ = tx.send(r); }
}

#[allow(clippy::too_many_arguments)]
fn spawn_claude(inner: &Arc<Inner>, key: &str, sid: &str, args: &[String], cwd: &str, model: &str, no: u64, tx: &mpsc::UnboundedSender<Msg>) -> Result<(), String> {
    use std::process::{Command, Stdio};
    let path = format!("{}:/opt/homebrew/bin:/usr/local/bin", std::env::var("PATH").unwrap_or_default());
    let args = with_own_exe(args);
    forget_ended(inner);
    let mut child = Command::new(&inner.claude).args(&args).current_dir(cwd).env("PATH", path).env("TERN_SESSION_MODEL", model).envs(crate::core::engine::STREAM_ENV)
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("Could not start claude on the other Mac: {e}"))?;
    let pid = child.id();
    let (stdout, stderr) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    inner.sess.lock().unwrap().insert(key.to_string(), HostSess { busy: false, pid, stdin: child.stdin.take().map(|s| input(Box::new(s))), pty: None, log: VecDeque::new(), next: 0, sink: Some((no, tx.clone())), done: false, bytes: 0, small_log: false, ended: None });
    let push = { let inner = inner.clone(); let (key, sid) = (key.to_string(), sid.to_string()); move |ev: SessEv| {
        let mut m = inner.sess.lock().unwrap();
        let Some(s) = m.get_mut(&key).filter(|s| s.pid == pid) else { return };
        s.next += 1; let seq = s.next;
        if matches!(ev, SessEv::Exited(_)) { s.done = true; s.stdin = None; s.busy = false; }
        if let SessEv::Line(l) = &ev { if l.contains("\"type\":\"result\"") { s.busy = false; } }
        if let Some((_, tx)) = &s.sink { if tx.send(Msg::Ev { sid: sid.clone(), seq, ev: ev.clone() }).is_err() { s.sink = None; } }
        keep(s, seq, ev);
    } };
    let push = Arc::new(push);
    // Tern's tools in this session ask the window of the Mac that started it (ask_guest)
    { let p = push.clone(); SINKS.lock().unwrap().get_or_insert_with(HashMap::new).insert(sid.to_string(), (pid, Arc::new(move |ev| p(ev)))); }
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
    let mut c = CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into()));
    c.arg("-l"); if let Some(x) = cmd { c.arg("-i"); c.arg("-c"); c.arg(x); }
    c.cwd(cwd); c.env("TERM", "xterm-256color"); c.env("PATH", crate::backend::extras::full_path());
    // builds (Gradle, Xcode) need this Mac's JDK and SDK
    // (the project's own JDK / SDK when set: paths on this Mac)
    if let Some((jh, ah)) = task_env { let tc = crate::core::files::run::toolchain_impl(cwd, jh, ah); for (k, v) in crate::core::files::run::task_env(&tc) { c.env(k, v); } }
    let mut child = pair.slave.spawn_command(c).map_err(|e| format!("Could not open a terminal on the other Mac: {e}"))?;
    drop(pair.slave);
    let pid = child.process_id().unwrap_or(0);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    inner.sess.lock().unwrap().insert(key.to_string(), HostSess { busy: false, pid, stdin: Some(input(writer)), pty: Some(pair.master), log: VecDeque::new(), next: 0, sink: Some((no, tx.clone())), done: false, bytes: 0, small_log: false, ended: None });
    let (inner2, key2, tid2) = (inner.clone(), key.to_string(), tid.to_string());
    let push = move |ev: SessEv| {
        let mut m = inner2.sess.lock().unwrap();
        let Some(s) = m.get_mut(&key2).filter(|s| s.pid == pid) else { return };
        s.next += 1; let seq = s.next;
        if matches!(ev, SessEv::Exited(_)) { s.done = true; s.stdin = None; s.pty = None; }
        if let Some((_, tx)) = &s.sink { if tx.send(Msg::Ev { sid: tid2.clone(), seq, ev: ev.clone() }).is_err() { s.sink = None; } }
        keep(s, seq, ev);
    };
    std::thread::spawn(move || {
        use base64::Engine;
        let mut buf = [0u8; 16384];
        while let Ok(n) = reader.read(&mut buf) { if n == 0 { break } push(SessEv::Bytes(base64::engine::general_purpose::STANDARD.encode(&buf[..n]))); }
        let code = child.wait().ok().map(|s| s.exit_code() as i32).unwrap_or(-1);
        push(SessEv::Exited(code));
    });
    Ok(())
}

/// Tern's helpers a guest may run here (each takes its folder on this Mac).
pub fn call(f: &str, a: &serde_json::Value) -> Result<serde_json::Value, String> {
    use crate::core::files;
    use serde_json::json;
    let s = |k: &str| a[k].as_str().unwrap_or_default().to_string();
    let b = |k: &str| a[k].as_bool().unwrap_or(false);
    Ok(match f {
        "history" => json!(files::history(&s("root"))),
        "transcript" => json!(files::transcript(&s("root"), &s("id"))),
        "rewind" => json!(files::rewind(&s("root"), &s("id"), a["keep"].as_u64().unwrap_or(0) as usize)?),
        "slash" => json!(files::slash(&s("root"))),
        "shell" => json!(files::shell_exec(&s("cwd"), &s("cmd"))?),
        "files" => json!(files::search_files(&s("root"), a["limit"].as_u64().unwrap_or(200_000) as usize)),
        "index" => {
            let (root, inc) = (s("root"), b("include"));
            let fl: Vec<String> = files::search::walk(&root, inc).filter(|e| e.file_type().is_some_and(|t| t.is_file())).map(|e| e.path().to_string_lossy().to_string()).take(200_000).collect();
            let syms = futures::executor::block_on(files::search::index_symbols(root, Some(inc)));
            json!({ "files": fl, "syms": syms })
        }
        "search_text" => json!(files::search::search_text_impl(&s("root"), &s("q"), b("case"), a["limit"].as_u64().unwrap_or(300) as usize, b("include"))),
        "run_info" => { let root = s("root"); json!([files::run::project_info_impl(&root), files::run::toolchain_impl(&root, &s("jh"), &s("ah")), crate::ui::overlays::detect_tasks(&root)]) }
        "checkpoint_create" => json!(files::agents::checkpoint_create(s("cwd"), s("label"))),
        "checkpoint_restore" => json!(files::agents::checkpoint_restore(s("cwd"), s("sha"))?),
        "checkpoint_files" => json!(files::agents::checkpoint_files(s("cwd"), s("before"), a["after"].as_str().map(str::to_string))?),
        "lsp_server" => { let (lang, root) = (s("lang"), s("root")); let (bin, args) = crate::core::lsp::server_for(&lang, &root)?; json!([bin, args, crate::core::lsp::init_options(&lang, &root)]) }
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
        // what changed in a folder the other Mac shows (made, removed, renamed, written here — by anyone), after its last look
        "fs_changes" => { let root = s("root"); crate::core::fswatch::watch_guest(&root)?; crate::core::fswatch::drop_idle(std::time::Duration::from_secs(300)); let c = crate::core::fswatch::changes(&root, a["after"].as_u64().unwrap_or(0)); json!({"seq": c.seq, "paths": c.paths, "git": c.git, "all": c.all}) }
        "commit" => { let root = s("root"); crate::core::fsx::git(&root, &["add", "-A"])?; crate::core::fsx::git(&root, &["commit", "-m", &s("msg")])?; json!(true) }
        _ => return Err(format!("Tern on the other Mac does not know \"{f}\" (update both Macs to the same version)")),
    })
}

/// A program with plain pipes for a guest (a language server for its project).
#[allow(clippy::too_many_arguments)]
fn spawn_proc(inner: &Arc<Inner>, key: &str, tid: &str, bin: &str, args: &[String], cwd: &str, no: u64, tx: &mpsc::UnboundedSender<Msg>) -> Result<(), String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    let mut child = Command::new(bin).args(args).current_dir(cwd).env("PATH", crate::backend::extras::full_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    let mut out = child.stdout.take().ok_or("no output")?;
    inner.sess.lock().unwrap().insert(key.to_string(), HostSess { busy: false, pid, stdin: child.stdin.take().map(|s| input(Box::new(s))), pty: None, log: VecDeque::new(), next: 0, sink: Some((no, tx.clone())), done: false, bytes: 0, small_log: false, ended: None });
    let (inner2, key2, tid2) = (inner.clone(), key.to_string(), tid.to_string());
    let push = move |ev: SessEv| {
        let mut m = inner2.sess.lock().unwrap();
        let Some(s) = m.get_mut(&key2).filter(|s| s.pid == pid) else { return };
        s.next += 1; let seq = s.next;
        if matches!(ev, SessEv::Exited(_)) { s.done = true; s.stdin = None; }
        if let Some((_, tx)) = &s.sink { if tx.send(Msg::Ev { sid: tid2.clone(), seq, ev: ev.clone() }).is_err() { s.sink = None; } }
        keep(s, seq, ev);
    };
    std::thread::spawn(move || {
        use base64::Engine;
        let mut buf = [0u8; 32768];
        while let Ok(n) = out.read(&mut buf) { if n == 0 { break } push(SessEv::Bytes(base64::engine::general_purpose::STANDARD.encode(&buf[..n]))); }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        push(SessEv::Exited(code));
    });
    Ok(())
}

/// An extra stream from a guest: connect to the address it names (on this Mac's network), then pass bytes both ways.
async fn tunnel_in(mut send: iroh::endpoint::SendStream, mut recv: iroh::endpoint::RecvStream) {
    let Ok(Msg::Tunnel { host, port }) = read_msg(&mut recv).await else { return };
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
    use super::*;
    fn sess(small: bool) -> HostSess { HostSess { busy: false, pid: 0, stdin: None, pty: None, log: VecDeque::new(), next: 0, sink: None, done: false, bytes: 0, small_log: small, ended: None } }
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
}
