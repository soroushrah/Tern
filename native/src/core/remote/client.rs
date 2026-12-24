//! The Mac you sit at: one link per remote Mac, shared by its projects and sessions. It reconnects by itself, and
//! when it is back it asks each running Claude session for the output it missed.
use super::auth;
use super::proto::{read_any, read_msg, write_msg, Got, Msg, Op, SessEv, MAX_MSG, VERSION};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    Connecting,
    /// the other machine's user is being asked (no_pw: a password was given but that Mac has none set)
    Waiting { no_pw: bool },
    /// in; `version`: the other machine's Tern (empty from Terns before 0.1.20)
    Online { host: String, home: String, version: String, via: String, rtt: u32 },
    /// lost or not reached; trying again
    Offline(String),
    /// not let in (wrong password, not allowed): no more tries until you connect again
    Denied(String),
}
impl LinkState { pub fn online(&self) -> bool { matches!(self, LinkState::Online { .. }) } }

type Pending = Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>;

pub struct LInner {
    ep: iroh::Endpoint,
    target: iroh::EndpointAddr,
    name: String,
    password: Mutex<Option<String>>,
    state: watch::Sender<LinkState>,
    out: Mutex<Option<mpsc::UnboundedSender<Msg>>>,
    /// the connection while online (extra streams: pages loaded through the other machine)
    conn: Mutex<Option<iroh::endpoint::Connection>>,
    pending: Pending,
    next: AtomicU64,
    /// running sessions → the last output number received
    pub(super) sess: Mutex<HashMap<String, u64>>,
    /// each session's Claude process as last seen (its output numbers begin again with each process)
    epochs: Mutex<HashMap<String, u32>>,
    events: Box<dyn Fn(String, SessEv) + Send + Sync>,
    stop: AtomicBool,
    /// what the other side's Tern can do (its Welcome's caps; empty from older Terns)
    pub(super) caps: Mutex<Vec<String>>,
    /// a reconnect is wanted now (instead of waiting out the pause)
    kick: tokio::sync::Notify,
    /// a connection loop is going (one at a time: never two knocking at once)
    running: AtomicBool,
}

#[derive(Clone)]
pub struct Link { pub inner: Arc<LInner> }

/// Pauses between tries while the other machine cannot be reached.
const BACKOFF: [u64; 6] = [1, 2, 4, 8, 15, 30];
const CALL_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

impl Link {
    pub fn open(ep: iroh::Endpoint, target: impl Into<iroh::EndpointAddr>, name: String, password: Option<String>, events: impl Fn(String, SessEv) + Send + Sync + 'static) -> Link {
        let (state, _) = watch::channel(LinkState::Connecting);
        let inner = Arc::new(LInner { ep, target: target.into(), name, password: Mutex::new(password), state, out: Mutex::new(None), conn: Mutex::new(None), pending: Default::default(), next: AtomicU64::new(1), sess: Default::default(), epochs: Default::default(), caps: Default::default(), events: Box::new(events), stop: AtomicBool::new(false), kick: Default::default(), running: AtomicBool::new(true) });
        let l = Link { inner };
        let i2 = l.inner.clone();
        super::rt().spawn(async move { run(i2).await });
        l
    }
    pub fn state(&self) -> LinkState { self.inner.state.borrow().clone() }
    /// The other side's Tern can do this (see proto::CAPS).
    pub fn caps(&self) -> Vec<String> { self.inner.caps.lock().unwrap().clone() }
    #[cfg(test)] pub fn forget_cap(&self, cap: &str) { self.inner.caps.lock().unwrap().retain(|c| c != cap); }
    pub fn has(&self, cap: &str) -> bool { self.inner.caps.lock().unwrap().iter().any(|c| c == cap) }
    pub fn watch(&self) -> watch::Receiver<LinkState> { self.inner.state.subscribe() }
    /// Try again now, with this password (after Denied or while offline).
    pub fn retry(&self, password: Option<String>) {
        if password.is_some() { *self.inner.password.lock().unwrap() = password; }
        self.inner.kick.notify_one();
        // after "not let in" the loop has ended: start one again (only one at a time)
        if !self.inner.running.swap(true, Ordering::SeqCst) { let i2 = self.inner.clone(); super::rt().spawn(async move { run(i2).await }); }
    }
    pub fn close(&self) { self.inner.stop.store(true, Ordering::Relaxed); self.inner.kick.notify_one(); if let Some(o) = self.inner.out.lock().unwrap().take() { drop(o); } }
    pub async fn call(&self, op: Op) -> Result<Value, String> { call(&self.inner, op).await }
    /// A stream to `host:port` as the other machine reaches it (for pages loaded through it).
    pub async fn tunnel(&self, host: &str, port: u16) -> Result<(iroh::endpoint::SendStream, iroh::endpoint::RecvStream), String> {
        let conn = self.inner.conn.lock().unwrap().clone().ok_or("not connected to the other machine")?;
        let (mut s, mut r) = conn.open_bi().await.map_err(|e| e.to_string())?;
        write_msg(&mut s, &Msg::Tunnel { host: host.to_string(), port }).await.map_err(|e| e.to_string())?;
        match tokio::time::timeout(std::time::Duration::from_secs(15), read_msg(&mut r)).await {
            Ok(Ok(Msg::TunnelOk)) => Ok((s, r)),
            Ok(Ok(Msg::TunnelErr { why })) => Err(why),
            Ok(_) => Err("Tern on the other machine cannot load pages for this one yet (update it)".into()),
            Err(_) => Err("no answer from the other machine".into()),
        }
    }
    /// Wait until connected (or not let in, or too long): right after start-up the link is still connecting.
    pub async fn online(&self, wait: std::time::Duration) -> Result<(), String> {
        let mut rx = self.inner.state.subscribe();
        let r = tokio::time::timeout(wait, async { loop {
            match &*rx.borrow_and_update() { LinkState::Online { .. } => return Ok(()), LinkState::Denied(w) => return Err(w.clone()), _ => {} }
            if rx.changed().await.is_err() { return Err("closed".to_string()) }
        } }).await;
        match r { Ok(x) => x, Err(_) => Err(offline_text(&self.state())) }
    }
    /// Start Claude on the other machine; its output comes to `events` from now on, also after reconnects.
    pub async fn start(&self, sid: &str, args: Vec<String>, cwd: String, model: String) -> Result<(), String> { self.start_typed(sid, args, cwd, model, None).await }
    /// The same with what the session wants, typed (a machine with "typed_start" builds Claude's arguments from it).
    pub async fn start_typed(&self, sid: &str, args: Vec<String>, cwd: String, model: String, opts: Option<super::proto::StartSpec>) -> Result<(), String> {
        self.inner.sess.lock().unwrap().entry(sid.to_string()).or_insert(0);
        let opts = opts.filter(|_| self.has("typed_start"));
        let r = call(&self.inner, Op::Start { sid: sid.into(), args, cwd, model, opts }).await;
        if r.is_err() { self.inner.sess.lock().unwrap().remove(sid); }
        // it ran already (another device): what came before is not this device's to receive again at a reconnect
        if let Ok(v) = &r {
            // a new Claude: its numbers start at 0 here too
            if let Some(e) = v["epoch"].as_u64() { let old = self.inner.epochs.lock().unwrap().insert(sid.to_string(), e as u32); if old.is_some_and(|o| o != e as u32) { if let Some(last) = self.inner.sess.lock().unwrap().get_mut(sid) { *last = 0; } } }
            if let Some(n) = v["next"].as_u64() { if let Some(last) = self.inner.sess.lock().unwrap().get_mut(sid) { *last = (*last).max(n); } }
        }
        r.map(|_| ())
    }
    /// Open a terminal on the other machine; its output comes to `events` (also after reconnects).
    pub async fn open_pty(&self, tid: &str, cwd: String, cmd: Option<String>, rows: u16, cols: u16, task_env: Option<(String, String)>) -> Result<(), String> {
        self.inner.sess.lock().unwrap().entry(tid.to_string()).or_insert(0);
        let (jh, ah) = task_env.clone().unwrap_or_default();
        let r = call(&self.inner, Op::PtyOpen { tid: tid.into(), cwd, cmd, rows, cols, task_env: task_env.is_some(), java_home: jh, android_home: ah }).await;
        if r.is_err() { self.inner.sess.lock().unwrap().remove(tid); }
        r.map(|_| ())
    }
    /// Show a session that runs on the other machine as it is now (its history comes from Claude's transcript): its
    /// output comes to `events` from now on, with the message being written and any question waiting for an answer.
    /// Its answer: the machine's count of whole messages when it joined (None from an older Tern).
    pub async fn join(&self, sid: &str) -> Result<Option<u64>, String> {
        self.inner.sess.lock().unwrap().insert(sid.to_string(), 0);
        let r = call(&self.inner, Op::Attach { sid: sid.into(), after: super::proto::JOIN, epoch: None }).await;
        match r {
            Err(e) => { self.inner.sess.lock().unwrap().remove(sid); Err(e) }
            // from here on: a reconnect asks only for what came after this (nothing old is sent again)
            Ok(v) => {
                if let Some(e) = v["epoch"].as_u64() { self.inner.epochs.lock().unwrap().insert(sid.to_string(), e as u32); }
                let n = v["next"].as_u64().or(v.as_u64()).unwrap_or(0); if let Some(last) = self.inner.sess.lock().unwrap().get_mut(sid) { *last = (*last).max(n); } Ok(v["rev"].as_u64())
            }
        }
    }
    pub async fn send(&self, sid: &str, line: String) -> Result<(), String> { call(&self.inner, Op::Send { sid: sid.into(), line }).await.map(|_| ()) }
    pub async fn stop(&self, sid: &str) { self.inner.sess.lock().unwrap().remove(sid); self.inner.epochs.lock().unwrap().remove(sid); let _ = call(&self.inner, Op::Stop { sid: sid.into() }).await; }
    #[allow(dead_code)] pub fn running(&self, sid: &str) -> bool { self.inner.sess.lock().unwrap().contains_key(sid) }
}

async fn call(inner: &Arc<LInner>, op: Op) -> Result<Value, String> {
    let out = inner.out.lock().unwrap().clone().ok_or_else(|| offline_text(&inner.state.borrow()))?;
    let id = inner.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    inner.pending.lock().unwrap().insert(id, tx);
    if out.send(Msg::Req { id, op }).is_err() { inner.pending.lock().unwrap().remove(&id); return Err("The other machine is not connected".into()) }
    match tokio::time::timeout(CALL_WAIT, rx).await {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => Err("The connection to the other machine was lost".into()),
        Err(_) => { inner.pending.lock().unwrap().remove(&id); Err("The other machine did not answer in time".into()) }
    }
}
fn offline_text(s: &LinkState) -> String {
    match s { LinkState::Denied(w) => w.clone(), LinkState::Offline(w) => format!("The other machine is not connected: {w}"), LinkState::Waiting { .. } => "Waiting for the other machine to let you in".into(), _ => "Connecting to the other machine…".into() }
}

async fn run(inner: Arc<LInner>) {
    struct Done(Arc<LInner>);
    impl Drop for Done { fn drop(&mut self) { self.0.running.store(false, Ordering::SeqCst); } }
    let _done = Done(inner.clone());
    let mut tries = 0usize;
    while !inner.stop.load(Ordering::Relaxed) {
        let _ = inner.state.send_replace(LinkState::Connecting);
        match once(&inner).await {
            Ok(()) => { tries = 0; let _ = inner.state.send_replace(LinkState::Offline("The connection was lost".into())); }
            // not let in: the loop ends. It says so only after it counts as ended, so a retry right after the answer
            // (Connect again, a new code) always starts a new one instead of waking this one as it leaves
            Err(Fail::Denied(w)) => { inner.running.store(false, Ordering::SeqCst); let _ = inner.state.send_replace(LinkState::Denied(w)); return }
            Err(Fail::Other(e)) => { let _ = inner.state.send_replace(LinkState::Offline(e)); }
        }
        if inner.stop.load(Ordering::Relaxed) { break }
        let wait = BACKOFF[tries.min(BACKOFF.len() - 1)]; tries += 1;
        tokio::select! { _ = tokio::time::sleep(std::time::Duration::from_secs(wait)) => {}, _ = inner.kick.notified() => { tries = 0; } }
    }
}

enum Fail { Denied(String), Other(String) }

/// One connection, from knocking to losing it.
async fn once(inner: &Arc<LInner>) -> Result<(), Fail> {
    let o = |e: &dyn std::fmt::Display| Fail::Other(e.to_string());
    // on the same network: asked there first, then connected straight to it (no server in between)
    let mut conn = None;
    if inner.target.addrs.is_empty() {
        if let Some(a) = super::lan::find(&inner.target.id.to_string(), std::time::Duration::from_millis(700)).await {
            let at = iroh::EndpointAddr::from_parts(inner.target.id, [iroh::TransportAddr::Ip(a)]);
            if let Ok(Ok(c)) = tokio::time::timeout(std::time::Duration::from_secs(6), inner.ep.connect(at, super::ALPN)).await { conn = Some(c); }
        }
    }
    let servers = super::servers_on() || std::env::var("TERN_REMOTE_LOCAL").is_ok();
    let conn = match conn { Some(c) => c, None => {
        if !servers && inner.target.addrs.is_empty() { return Err(Fail::Other("Not found on this network. n0's servers are off (Settings → Sharing), so only machines on the same network can be reached.".into())) }
        tokio::time::timeout(std::time::Duration::from_secs(30), inner.ep.connect(inner.target.clone(), super::ALPN)).await
            .map_err(|_| Fail::Other("The other machine did not answer. Is it on, with Tern open and remote access allowed?".into()))?
            .map_err(|e| Fail::Other(format!("Could not reach the other machine ({e})")))? } };
    let host_id = conn.remote_id().to_string();
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| o(&e))?;
    write_msg(&mut send, &Msg::Hello { name: inner.name.clone(), version: VERSION, proof: None, caps: super::proto::caps(), app: crate::core::update::current().to_string() }).await.map_err(|e| o(&e))?;
    let mut no_pw = false; let host_name: String; let host_version: String;
    let home = loop {
        // anything a newer Tern says before its Welcome that this one does not know is skipped
        let got = read_any(&mut recv, MAX_MSG).await.map_err(|_| Fail::Other("The other machine closed the connection".into()))?;
        let Got::Msg(m) = got else { continue };
        match m {
            Msg::Welcome { home, name, version, caps } => { host_name = name; host_version = version; *inner.caps.lock().unwrap() = caps; break home }
            Msg::Denied { why } => return Err(Fail::Denied(why)),
            Msg::Waiting => { let _ = inner.state.send_replace(LinkState::Waiting { no_pw }); }
            Msg::Challenge { nonce, salt, version, .. } => {
                if version != VERSION { return Err(Fail::Denied(format!("The other machine has a different Tern (protocol {version}, here {VERSION}). Update both to the same version."))) }
                let pw = inner.password.lock().unwrap().clone();
                no_pw = pw.is_some() && salt.is_none();
                let proof = match (pw, salt) { (Some(p), Some(s)) => { let me = inner.ep.id().to_string(); let host = host_id.clone(); Some(tokio::task::spawn_blocking(move || auth::proof(&auth::hash(&p, s.as_bytes()), &nonce, &me, &host)).await.map_err(|e| o(&e))?) } _ => None };
                write_msg(&mut send, &Msg::Hello { name: inner.name.clone(), version: VERSION, proof, caps: super::proto::caps(), app: crate::core::update::current().to_string() }).await.map_err(|e| o(&e))?;
            }
            _ => {}
        }
    };
    let host = if host_name.is_empty() { conn.remote_id().fmt_short().to_string() } else { host_name };
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    *inner.out.lock().unwrap() = Some(tx);
    *inner.conn.lock().unwrap() = Some(conn.clone());
    // what was running before this connection (taken before it is announced: something started from now on is new,
    // and asking for its missed output would find nothing there yet and end it)
    let again: Vec<(String, u64)> = inner.sess.lock().unwrap().iter().map(|(k, v)| (k.clone(), *v)).collect();
    let (via, rtt) = super::lan::describe(&conn);
    let _ = inner.state.send_replace(LinkState::Online { host, home, version: host_version, via, rtt });
    // (0.10.0) this device's own Claude account for each of its projects there: the machine keeps them, so what it
    // starts by itself (automations, team tasks, a session after it restarted) uses them too
    if let Some(args) = crate::core::accounts::remote_payload(&inner.target.id.to_string()) {
        let i4 = inner.clone(); tokio::spawn(async move { let _ = call(&i4, Op::Call { f: "my_projects".into(), args }).await; }); }
    // how it reaches the other machine (relay, or direct once the Macs found a way): shown in the globe menu
    let (c2, i3) = (conn.clone(), inner.clone());
    let paths = tokio::spawn(async move {
        use futures::StreamExt;
        let mut s = c2.paths_stream();
        while s.next().await.is_some() {
            let (v, r) = super::lan::describe(&c2);
            i3.state.send_if_modified(|st| match st { LinkState::Online { via, rtt, .. } if *via != v || (*rtt).abs_diff(r) > 20 => { *via = v.clone(); *rtt = r; true } _ => false });
        }
    });
    let writer = tokio::spawn(async move { while let Some(m) = rx.recv().await { if write_msg(&mut send, &m).await.is_err() { break } } });
    for (sid, after) in again {
        let i2 = inner.clone();
        tokio::spawn(async move {
            let epoch = i2.epochs.lock().unwrap().get(&sid).copied();
            match call(&i2, Op::Attach { sid: sid.clone(), after, epoch }).await {
                Err(e) => if e == "gone" { i2.sess.lock().unwrap().remove(&sid); i2.epochs.lock().unwrap().remove(&sid); (i2.events)(sid, SessEv::Exited(-1)); },
                // Claude was started again meanwhile (by another device, a restart of the machine): this device starts
                // over with the new one, and its window reads the conversation again
                Ok(v) if v["restarted"] == true => {
                    let e = v["epoch"].as_u64().unwrap_or(0) as u32;
                    i2.epochs.lock().unwrap().insert(sid.clone(), e);
                    if let Some(last) = i2.sess.lock().unwrap().get_mut(&sid) { *last = 0; }
                    // the old Claude's half-written paragraph goes; the conversation is read again
                    (i2.events)(sid.clone(), SessEv::Line(r#"{"type":"tern","what":"drop_open"}"#.into()));
                    (i2.events)(sid.clone(), SessEv::Line(r#"{"type":"tern","what":"gap"}"#.into()));
                    // ended or started once more meanwhile: as at the first attach
                    match call(&i2, Op::Attach { sid: sid.clone(), after: 0, epoch: Some(e) }).await {
                        Err(e) if e == "gone" => { i2.sess.lock().unwrap().remove(&sid); i2.epochs.lock().unwrap().remove(&sid); (i2.events)(sid, SessEv::Exited(-1)); }
                        Ok(v) if v["restarted"] == true => { i2.sess.lock().unwrap().remove(&sid); i2.epochs.lock().unwrap().remove(&sid); (i2.events)(sid, SessEv::Exited(-1)); }
                        _ => {}
                    }
                }
                Ok(_) => {}
            }
        });
    }
    while let Ok(got) = read_any(&mut recv, MAX_MSG).await {
        // something from a newer Tern: skipped (a request is answered), the link stays up
        let m = match got {
            Got::Msg(m) => m,
            Got::Unknown { kind, id } => { if let Some(id) = id { if let Some(tx) = inner.out.lock().unwrap().as_ref() { let _ = tx.send(Msg::Resp { id, ok: None, err: Some(super::host::unknown_text(&kind)) }); } } continue }
        };
        match m {
            // a request from the other side: this Tern serves none yet; it answers so the other side need not wait
            Msg::Req { id, op } => { let kind = serde_json::to_value(&op).ok().and_then(|v| v["op"].as_str().map(str::to_string)).unwrap_or("?".into()); if let Some(tx) = inner.out.lock().unwrap().as_ref() { let _ = tx.send(Msg::Resp { id, ok: None, err: Some(super::host::unknown_text(&kind)) }); } }
            Msg::Resp { id, ok, err } => { if let Some(tx) = inner.pending.lock().unwrap().remove(&id) { let _ = tx.send(match err { Some(e) => Err(e), None => Ok(ok.unwrap_or(Value::Null)) }); } }
            Msg::Ev { sid, seq, ev } => {
                let fresh = { let mut m = inner.sess.lock().unwrap(); match m.get_mut(&sid) { Some(last) if seq > *last => { *last = seq; true } _ => false } };
                if !fresh { continue }
                if matches!(ev, SessEv::Exited(_)) { inner.sess.lock().unwrap().remove(&sid); inner.epochs.lock().unwrap().remove(&sid); }
                (inner.events)(sid, ev);
            }
            _ => {}
        }
        if inner.stop.load(Ordering::Relaxed) { break }
    }
    *inner.out.lock().unwrap() = None;
    writer.abort(); paths.abort();
    *inner.conn.lock().unwrap() = None;
    for (_, tx) in inner.pending.lock().unwrap().drain() { let _ = tx.send(Err("The connection to the other machine was lost".into())); }
    conn.close(0u32.into(), b"bye");
    Ok(())
}
