//! The Mac you sit at: one link per remote Mac, shared by its projects and sessions. It reconnects by itself, and
//! when it is back it asks each running Claude session for the output it missed.
use super::auth;
use super::proto::{read_msg, write_msg, Msg, Op, SessEv, VERSION};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(Clone, Debug, PartialEq)]
pub enum LinkState {
    Connecting,
    /// the other Mac's user is being asked
    Waiting,
    Online { host: String, home: String },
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
    pending: Pending,
    next: AtomicU64,
    /// running sessions → the last output number received
    pub(super) sess: Mutex<HashMap<String, u64>>,
    events: Box<dyn Fn(String, SessEv) + Send + Sync>,
    stop: AtomicBool,
    /// a reconnect is wanted now (instead of waiting out the pause)
    kick: tokio::sync::Notify,
}

#[derive(Clone)]
pub struct Link { pub inner: Arc<LInner> }

/// Pauses between tries while the other Mac cannot be reached.
const BACKOFF: [u64; 6] = [1, 2, 4, 8, 15, 30];
const CALL_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

impl Link {
    pub fn open(ep: iroh::Endpoint, target: impl Into<iroh::EndpointAddr>, name: String, password: Option<String>, events: impl Fn(String, SessEv) + Send + Sync + 'static) -> Link {
        let (state, _) = watch::channel(LinkState::Connecting);
        let inner = Arc::new(LInner { ep, target: target.into(), name, password: Mutex::new(password), state, out: Mutex::new(None), pending: Default::default(), next: AtomicU64::new(1), sess: Default::default(), events: Box::new(events), stop: AtomicBool::new(false), kick: Default::default() });
        let l = Link { inner };
        let i2 = l.inner.clone();
        super::rt().spawn(async move { run(i2).await });
        l
    }
    pub fn state(&self) -> LinkState { self.inner.state.borrow().clone() }
    pub fn watch(&self) -> watch::Receiver<LinkState> { self.inner.state.subscribe() }
    /// Try again now, with this password (after Denied or while offline).
    pub fn retry(&self, password: Option<String>) {
        if password.is_some() { *self.inner.password.lock().unwrap() = password; }
        let was_denied = matches!(self.state(), LinkState::Denied(_));
        self.inner.kick.notify_one();
        if was_denied { let i2 = self.inner.clone(); super::rt().spawn(async move { run(i2).await }); }
    }
    pub fn close(&self) { self.inner.stop.store(true, Ordering::Relaxed); self.inner.kick.notify_one(); if let Some(o) = self.inner.out.lock().unwrap().take() { drop(o); } }
    pub async fn call(&self, op: Op) -> Result<Value, String> { call(&self.inner, op).await }
    /// Wait until connected (or not let in, or too long): right after start-up the link is still connecting.
    pub async fn online(&self, wait: std::time::Duration) -> Result<(), String> {
        let mut rx = self.inner.state.subscribe();
        let r = tokio::time::timeout(wait, async { loop {
            match &*rx.borrow_and_update() { LinkState::Online { .. } => return Ok(()), LinkState::Denied(w) => return Err(w.clone()), _ => {} }
            if rx.changed().await.is_err() { return Err("closed".to_string()) }
        } }).await;
        match r { Ok(x) => x, Err(_) => Err(offline_text(&self.state())) }
    }
    /// Start Claude on the other Mac; its output comes to `events` from now on, also after reconnects.
    pub async fn start(&self, sid: &str, args: Vec<String>, cwd: String, model: String) -> Result<(), String> {
        self.inner.sess.lock().unwrap().entry(sid.to_string()).or_insert(0);
        let r = call(&self.inner, Op::Start { sid: sid.into(), args, cwd, model }).await;
        if r.is_err() { self.inner.sess.lock().unwrap().remove(sid); }
        r.map(|_| ())
    }
    /// Open a terminal on the other Mac; its output comes to `events` (also after reconnects).
    pub async fn open_pty(&self, tid: &str, cwd: String, cmd: Option<String>, rows: u16, cols: u16, task_env: bool) -> Result<(), String> {
        self.inner.sess.lock().unwrap().entry(tid.to_string()).or_insert(0);
        let r = call(&self.inner, Op::PtyOpen { tid: tid.into(), cwd, cmd, rows, cols, task_env }).await;
        if r.is_err() { self.inner.sess.lock().unwrap().remove(tid); }
        r.map(|_| ())
    }
    pub async fn send(&self, sid: &str, line: String) -> Result<(), String> { call(&self.inner, Op::Send { sid: sid.into(), line }).await.map(|_| ()) }
    pub async fn stop(&self, sid: &str) { self.inner.sess.lock().unwrap().remove(sid); let _ = call(&self.inner, Op::Stop { sid: sid.into() }).await; }
    #[allow(dead_code)] pub fn running(&self, sid: &str) -> bool { self.inner.sess.lock().unwrap().contains_key(sid) }
}

async fn call(inner: &Arc<LInner>, op: Op) -> Result<Value, String> {
    let out = inner.out.lock().unwrap().clone().ok_or_else(|| offline_text(&inner.state.borrow()))?;
    let id = inner.next.fetch_add(1, Ordering::Relaxed);
    let (tx, rx) = oneshot::channel();
    inner.pending.lock().unwrap().insert(id, tx);
    if out.send(Msg::Req { id, op }).is_err() { inner.pending.lock().unwrap().remove(&id); return Err("The other Mac is not connected".into()) }
    match tokio::time::timeout(CALL_WAIT, rx).await {
        Ok(Ok(r)) => r,
        Ok(Err(_)) => Err("The connection to the other Mac was lost".into()),
        Err(_) => { inner.pending.lock().unwrap().remove(&id); Err("The other Mac did not answer in time".into()) }
    }
}
fn offline_text(s: &LinkState) -> String {
    match s { LinkState::Denied(w) => w.clone(), LinkState::Offline(w) => format!("The other Mac is not connected: {w}"), LinkState::Waiting => "Waiting for the other Mac to let you in".into(), _ => "Connecting to the other Mac…".into() }
}

async fn run(inner: Arc<LInner>) {
    let mut tries = 0usize;
    while !inner.stop.load(Ordering::Relaxed) {
        let _ = inner.state.send_replace(LinkState::Connecting);
        match once(&inner).await {
            Ok(()) => { tries = 0; let _ = inner.state.send_replace(LinkState::Offline("The connection was lost".into())); }
            Err(Fail::Denied(w)) => { let _ = inner.state.send_replace(LinkState::Denied(w)); return }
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
    let conn = tokio::time::timeout(std::time::Duration::from_secs(30), inner.ep.connect(inner.target.clone(), super::ALPN)).await
        .map_err(|_| Fail::Other("The other Mac did not answer. Is it on, with Tern open and remote access allowed?".into()))?
        .map_err(|e| Fail::Other(format!("Could not reach the other Mac ({e})")))?;
    let host_id = conn.remote_id().to_string();
    let (mut send, mut recv) = conn.open_bi().await.map_err(|e| o(&e))?;
    write_msg(&mut send, &Msg::Hello { name: inner.name.clone(), version: VERSION, proof: None }).await.map_err(|e| o(&e))?;
    let home = loop {
        match read_msg(&mut recv).await.map_err(|_| Fail::Other("The other Mac closed the connection".into()))? {
            Msg::Welcome { home } => break home,
            Msg::Denied { why } => return Err(Fail::Denied(why)),
            Msg::Waiting => { let _ = inner.state.send_replace(LinkState::Waiting); }
            Msg::Challenge { nonce, salt, version, .. } => {
                if version != VERSION { return Err(Fail::Denied(format!("The other Mac has a different Tern (protocol {version}, here {VERSION}). Update both to the same version."))) }
                let pw = inner.password.lock().unwrap().clone();
                let proof = match (pw, salt) { (Some(p), Some(s)) => { let me = inner.ep.id().to_string(); let host = host_id.clone(); Some(tokio::task::spawn_blocking(move || auth::proof(&auth::hash(&p, s.as_bytes()), &nonce, &me, &host)).await.map_err(|e| o(&e))?) } _ => None };
                write_msg(&mut send, &Msg::Hello { name: inner.name.clone(), version: VERSION, proof }).await.map_err(|e| o(&e))?;
            }
            _ => {}
        }
    };
    let host = conn.remote_id().fmt_short().to_string();
    let (tx, mut rx) = mpsc::unbounded_channel::<Msg>();
    *inner.out.lock().unwrap() = Some(tx);
    let _ = inner.state.send_replace(LinkState::Online { host, home });
    let writer = tokio::spawn(async move { while let Some(m) = rx.recv().await { if write_msg(&mut send, &m).await.is_err() { break } } });
    // back after a break: each running session sends what it missed
    let again: Vec<(String, u64)> = inner.sess.lock().unwrap().iter().map(|(k, v)| (k.clone(), *v)).collect();
    for (sid, after) in again {
        let i2 = inner.clone();
        tokio::spawn(async move { if let Err(e) = call(&i2, Op::Attach { sid: sid.clone(), after }).await { if e == "gone" { i2.sess.lock().unwrap().remove(&sid); (i2.events)(sid, SessEv::Exited(-1)); } } });
    }
    while let Ok(m) = read_msg(&mut recv).await {
        match m {
            Msg::Resp { id, ok, err } => { if let Some(tx) = inner.pending.lock().unwrap().remove(&id) { let _ = tx.send(match err { Some(e) => Err(e), None => Ok(ok.unwrap_or(Value::Null)) }); } }
            Msg::Ev { sid, seq, ev } => {
                let fresh = { let mut m = inner.sess.lock().unwrap(); match m.get_mut(&sid) { Some(last) if seq > *last => { *last = seq; true } _ => false } };
                if !fresh { continue }
                if matches!(ev, SessEv::Exited(_)) { inner.sess.lock().unwrap().remove(&sid); }
                (inner.events)(sid, ev);
            }
            _ => {}
        }
        if inner.stop.load(Ordering::Relaxed) { break }
    }
    *inner.out.lock().unwrap() = None;
    writer.abort();
    for (_, tx) in inner.pending.lock().unwrap().drain() { let _ = tx.send(Err("The connection to the other Mac was lost".into())); }
    conn.close(0u32.into(), b"bye");
    Ok(())
}
