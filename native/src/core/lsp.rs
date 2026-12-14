//! Language servers, like today's Tern (extras.rs server_for/lsp_install + lsp.ts): Intelephense, the TypeScript
//! server, Pyright and rust-analyzer, found in ~/.tern/servers, the project's node_modules or PATH. One server per
//! project and language group; it gets the open files and answers completion, hover, go-to-definition; its
//! diagnostics are shown in the editor.
use futures::channel::{mpsc::UnboundedSender, oneshot};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub struct Lang { pub lang: &'static str, pub lang_id: &'static str, pub group: &'static str, pub label: &'static str }
pub fn lang_info(path: &str) -> Option<Lang> {
    Some(match crate::core::fsx::kind_of(path) {
        "php" => Lang { lang: "php", lang_id: "php", group: "php", label: "Intelephense" },
        "ts" => Lang { lang: "ts", lang_id: "typescript", group: "ts", label: "TypeScript" },
        "tsx" => Lang { lang: "tsx", lang_id: "typescriptreact", group: "ts", label: "TypeScript" },
        "js" => Lang { lang: "js", lang_id: "javascript", group: "ts", label: "TypeScript" },
        "py" => Lang { lang: "py", lang_id: "python", group: "py", label: "Pyright" },
        "rs" => Lang { lang: "rs", lang_id: "rust", group: "rs", label: "rust-analyzer" },
        _ => return None,
    })
}
fn servers_dir() -> PathBuf { PathBuf::from(crate::backend::extras::home()).join(".tern/servers") }
/// (program, args) or Err("not-installed:<package>")
pub fn server_for(lang: &str, root: &str) -> Result<(PathBuf, Vec<String>), String> {
    let (bin, args, hint): (&str, &[&str], &str) = match lang {
        "php" => ("intelephense", &["--stdio"], "intelephense"),
        "ts" | "tsx" | "js" => ("typescript-language-server", &["--stdio"], "typescript-language-server"),
        "py" => ("pyright-langserver", &["--stdio"], "pyright"),
        "rs" => ("rust-analyzer", &[], "rust-analyzer"),
        _ => return Err(format!("no language server for {lang}")),
    };
    #[cfg(test)] LOOKED.with(|c| c.set(c.get() + 1));
    let full = crate::backend::extras::full_path();
    let mut cands = vec![servers_dir().join("node_modules/.bin").join(bin), Path::new(root).join("node_modules/.bin").join(bin)];
    if lang == "rs" { if let Ok(o) = Command::new("rustup").arg("which").arg("rust-analyzer").env("PATH", &full).output() { let p = String::from_utf8_lossy(&o.stdout).trim().to_string(); if !p.is_empty() { cands.push(PathBuf::from(p)); } } }
    for dir in full.split(':') { cands.push(Path::new(dir).join(bin)); }
    cands.into_iter().find(|c| c.is_file()).map(|c| (c, args.iter().map(|s| s.to_string()).collect())).ok_or_else(|| format!("not-installed:{hint}"))
}
/// For Settings → Language servers: what is missing for a language (None: installed), remembered for a few seconds
/// (looking runs `rustup which` for Rust: never on every redraw).
pub fn missing_cached(lang: &str, root: &str) -> Option<String> {
    static SEEN: Mutex<Option<HashMap<(String, String), (std::time::Instant, Option<String>)>>> = Mutex::new(None);
    let k = (lang.to_string(), root.to_string());
    if let Some((t, v)) = SEEN.lock().unwrap().as_ref().and_then(|m| m.get(&k).cloned()) { if t.elapsed() < std::time::Duration::from_secs(10) { return v } }
    let v = server_for(lang, root).err();
    SEEN.lock().unwrap().get_or_insert_with(HashMap::new).insert(k, (std::time::Instant::now(), v.clone()));
    v
}
#[cfg(test)] thread_local! { /** how often this thread looked for a server (tests) */ pub static LOOKED: std::cell::Cell<i64> = const { std::cell::Cell::new(0) }; }
pub fn init_options(lang: &str, root: &str) -> Option<Value> {
    if matches!(lang, "ts" | "tsx" | "js") && !Path::new(root).join("node_modules/typescript/lib/tsserver.js").is_file() {
        let p = servers_dir().join("node_modules/typescript/lib/tsserver.js");
        if p.is_file() { return Some(json!({"tsserver": {"path": p.to_string_lossy()}})) }
    }
    None
}
pub fn install_script(lang: &str) -> Option<&'static str> {
    Some(match lang { "php" => "npm i --prefix ~/.tern/servers intelephense", "ts" | "tsx" | "js" => "npm i --prefix ~/.tern/servers typescript-language-server typescript@5", "py" => "npm i --prefix ~/.tern/servers pyright", "rs" => "rustup component add rust-analyzer", _ => return None })
}
/// A path as a URI path: every byte but letters, digits, `-._~` and `/` percent-encoded (what vscode-uri, and so
/// Intelephense, the TypeScript server and Pyright, send: `@` is `%40`, `[` is `%5B`, `é` is `%C3%A9`).
fn enc(path: &str) -> String {
    let mut out = String::with_capacity(path.len() + 8);
    for b in path.bytes() { if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~' | b'/') { out.push(b as char) } else { out.push_str(&format!("%{b:02X}")) } }
    out
}
/// Every `%XX` back to its byte (a `%` without two hex digits stays as it is).
fn dec(s: &str) -> String {
    let b = s.as_bytes(); let mut out = Vec::with_capacity(b.len()); let mut i = 0;
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    while i < b.len() { if b[i] == b'%' && i + 2 < b.len() { if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) { out.push(h * 16 + l); i += 3; continue } } out.push(b[i]); i += 1; }
    String::from_utf8_lossy(&out).into_owned()
}
/// A file's URI; a file of another Mac is `file:///tern-remote/<ID><path>` (a valid URI; the server there sees its own paths).
pub fn uri_of(path: &str) -> String {
    if let Some((id, hp)) = super::remote::split(path) { return format!("file:///tern-remote/{id}{}", enc(hp)) }
    format!("file://{}", enc(path))
}
/// The path of a file URI (`file:///a/b`, `file://localhost/a/b`), fully percent-decoded.
pub fn path_of(uri: &str) -> String {
    let rest = uri.strip_prefix("file://").unwrap_or(uri);
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let p = dec(rest);
    if let Some(rest) = p.strip_prefix("/tern-remote/") { if let Some(i) = rest.find('/') { return super::remote::join(&rest[..i], &rest[i..]) } }
    p
}

#[derive(Clone, PartialEq, Debug)]
pub enum Status { Starting, Running, Missing(String), Error(String), Stopped }

pub enum Event { Diagnostics(String, Vec<lsp_types::Diagnostic>), Status(String, String, Status) } // (uri, ...) / (key, label, status)

pub struct Server {
    stdin: Mutex<Box<dyn Write + Send>>,
    child: Mutex<Option<Child>>,
    /// a server on another Mac: (its ID, the process id there)
    remote: Option<(String, String)>,
    next: AtomicI64,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>,
    /// what the server was last told about each open file: (version, text hash)
    docs: Mutex<HashMap<String, (i32, u64)>>,
    pub label: &'static str,
    /// stopped by Tern (idle, project closed): its end is no crash
    stopping: std::sync::atomic::AtomicBool,
}
/// Change every value that is a file URI (a whole string), wherever it is in a message.
fn map_uris(v: Value, f: &dyn Fn(&str) -> Option<String>) -> Value {
    match v {
        Value::String(s) => match f(&s) { Some(n) => Value::String(n), None => Value::String(s) },
        Value::Array(a) => Value::Array(a.into_iter().map(|x| map_uris(x, f)).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, x)| (k, map_uris(x, f))).collect()),
        x => x,
    }
}
pub(crate) fn frame(msg: &Value) -> Vec<u8> { let b = msg.to_string(); format!("Content-Length: {}\r\n\r\n{b}", b.len()).into_bytes() }
fn hash(t: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); h.finish() }

impl Server {
    fn send(&self, msg: Value) {
        // to a server on another Mac: its own paths
        let msg = match &self.remote { Some((id, _)) => { let from = format!("file:///tern-remote/{id}/"); map_uris(msg, &|u| u.strip_prefix(from.as_str()).map(|r| format!("file:///{r}"))) } None => msg };
        let mut s = self.stdin.lock().unwrap(); let _ = s.write_all(&frame(&msg)); let _ = s.flush();
    }
    pub fn notify(&self, method: &str, params: Value) { self.send(json!({"jsonrpc": "2.0", "method": method, "params": params})); }
    pub fn request(&self, method: &str, params: Value) -> oneshot::Receiver<Result<Value, String>> {
        let id = self.next.fetch_add(1, Ordering::Relaxed); let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        self.send(json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        rx
    }
    /// Tell the server about a file's current text (open it the first time; full text on change).
    pub fn sync(&self, path: &str, lang_id: &str, text: &str) {
        let uri = uri_of(path); let h = hash(text);
        let mut d = self.docs.lock().unwrap();
        match d.get(&uri).copied() {
            None => { d.insert(uri.clone(), (1, h)); drop(d); self.notify("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": lang_id, "version": 1, "text": text}})); }
            Some((v, old)) if old != h => { d.insert(uri.clone(), (v + 1, h)); drop(d); self.notify("textDocument/didChange", json!({"textDocument": {"uri": uri, "version": v + 1}, "contentChanges": [{"text": text}]})); }
            _ => {}
        }
    }
    /// The server has this file open (it was told its text).
    pub fn has(&self, path: &str) -> bool { self.docs.lock().unwrap().contains_key(&uri_of(path)) }
    pub fn close(&self, path: &str) { let uri = uri_of(path); if self.docs.lock().unwrap().remove(&uri).is_some() { self.notify("textDocument/didClose", json!({"textDocument": {"uri": uri}})); } }
    pub fn saved(&self, path: &str) { let uri = uri_of(path); if self.docs.lock().unwrap().contains_key(&uri) { self.notify("textDocument/didSave", json!({"textDocument": {"uri": uri}})); } }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.request("shutdown", Value::Null); self.notify("exit", Value::Null);
        if let Some(c) = self.child.lock().unwrap().as_mut() { let _ = c.kill(); }
        if let Some((_, tid)) = &self.remote { super::remote::proc_kill(tid); }
    }
}

#[derive(Default)]
pub struct Hub { pub servers: Mutex<HashMap<String, Arc<Server>>>, pub status: Mutex<HashMap<String, (String, Status)>>, pub off: std::sync::atomic::AtomicBool,
    /// when a server was found missing or failed to start (it is looked for again after a while: installed meanwhile,
    /// the other machine back)
    since: Mutex<HashMap<String, std::time::Instant>>,
    /// when each server ended by itself lately (a crash): started again, unless it keeps crashing
    crashes: Mutex<HashMap<String, Vec<std::time::Instant>>>,
    /// tests: this program stands in for every language's server (also with `off`)
    #[cfg(test)] pub test_bin: Mutex<Option<PathBuf>>,
}
/// How long "not installed" is believed before the server is looked for again.
const MISSING_RETRY: std::time::Duration = std::time::Duration::from_secs(30);
/// How long a server that failed to start (or kept crashing) is left alone.
const ERROR_RETRY: std::time::Duration = std::time::Duration::from_secs(120);

impl Hub {
    /// The server for a file (started on first use), or None when the language has none or it is not installed.
    pub fn server(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Option<Arc<Server>> {
        let info = lang_info(path)?;
        let key = format!("{root}::{}", info.group);
        if let Some(s) = self.servers.lock().unwrap().get(&key) { return Some(s.clone()) }
        #[cfg(test)] let test_bin = self.test_bin.lock().unwrap().clone();
        #[cfg(not(test))] let test_bin: Option<PathBuf> = None;
        if self.off.load(Ordering::Relaxed) && test_bin.is_none() { return None } // UI tests: no outside processes
        // missing or failed: looked for again after a while (installed meanwhile with brew or npm, the other Mac back)
        if let Some((_, st)) = self.status.lock().unwrap().get(&key) {
            let wait = match st { Status::Missing(_) => MISSING_RETRY, Status::Error(_) => ERROR_RETRY, _ => std::time::Duration::ZERO };
            if !wait.is_zero() && self.since.lock().unwrap().get(&key).is_none_or(|t| t.elapsed() < wait) { return None }
        }
        let set = |st: Status| { if matches!(st, Status::Missing(_) | Status::Error(_)) { self.since.lock().unwrap().insert(key.clone(), std::time::Instant::now()); } self.status.lock().unwrap().insert(key.clone(), (info.label.to_string(), st.clone())); let _ = tx.unbounded_send(Event::Status(key.clone(), info.label.to_string(), st)); };
        // a project on another Mac: its server runs there; started in the background (the editor attaches when it runs)
        if super::remote::is_remote(root) {
            if matches!(self.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting)) { return None }
            set(Status::Starting);
            let (me, root, tx, key, lang, label) = (self.clone(), root.to_string(), tx.clone(), key.clone(), info.lang, info.label);
            std::thread::spawn(move || {
                let st = |s: Status| { if matches!(s, Status::Missing(_) | Status::Error(_)) { me.since.lock().unwrap().insert(key.clone(), std::time::Instant::now()); } me.status.lock().unwrap().insert(key.clone(), (label.to_string(), s.clone())); let _ = tx.unbounded_send(Event::Status(key.clone(), label.to_string(), s)); };
                let found = super::remote::call(&root, "lsp_server", json!({"lang": lang, "root": root}));
                let (bin, args, init) = match found { Ok(v) => (v[0].as_str().unwrap_or_default().to_string(), v[1].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default(), v[2].clone()),
                    Err(e) => { st(if e.contains("not-installed") { Status::Missing(e.split("not-installed:").nth(1).unwrap_or(&e).trim().to_string()) } else { Status::Error(e) }); return } };
                // its group in the name: the other machine tells it about changes on its disk (`lsp-<group>-…`)
                let tid = format!("lsp-{}-{}", info.group, super::store::uid());
                match super::remote::proc_open(&tid, &root, &bin, &args) {
                    Ok((w, r)) => { let (id, _) = super::remote::split(&root).unwrap(); let host_root = super::remote::host_path(&root);
                        me.launch(key.clone(), info, Box::new(w), Box::new(r), None, Some((id.to_string(), tid)), &host_root, if init.is_null() { None } else { Some(init) }, &tx); }
                    Err(e) => st(Status::Error(e)),
                }
            });
            return None
        }
        let found = match test_bin { Some(b) => Ok((b, vec![])), None => server_for(info.lang, root) };
        let (bin, args) = match found { Ok(x) => x, Err(e) => { set(Status::Missing(e.trim_start_matches("not-installed:").to_string())); return None } };
        set(Status::Starting);
        let mut child = match Command::new(&bin).args(&args).current_dir(root).env("PATH", crate::backend::extras::full_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() { Ok(c) => c, Err(e) => { set(Status::Error(e.to_string())); return None } };
        let stdin = child.stdin.take()?; let stdout = child.stdout.take()?;
        let init = init_options(info.lang, root);
        Some(self.launch(key, info, Box::new(stdin), Box::new(stdout), Some(child), None, root, init, tx))
    }
    /// Talk to a started server: read its messages, initialize it, and keep it.
    #[allow(clippy::too_many_arguments)]
    fn launch(self: &Arc<Self>, key: String, info: Lang, stdin: Box<dyn Write + Send>, stdout: Box<dyn Read + Send>, child: Option<Child>, remote: Option<(String, String)>, root: &str, init: Option<Value>, tx: &UnboundedSender<Event>) -> Arc<Server> {
        let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>> = Default::default();
        let rid = remote.as_ref().map(|r| r.0.clone());
        let srv = Arc::new(Server { stdin: Mutex::new(stdin), child: Mutex::new(child), remote, next: AtomicI64::new(1), pending: pending.clone(), docs: Default::default(), label: info.label, stopping: Default::default() });
        // read the server's messages
        let (s2, tx2, key2, me) = (Arc::downgrade(&srv), tx.clone(), key.clone(), self.clone());
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop { let mut l = String::new(); if r.read_line(&mut l).unwrap_or(0) == 0 { me.ended(&key2, &s2, info.label, &tx2); return } let l = l.trim(); if l.is_empty() { break } if let Some(v) = l.strip_prefix("Content-Length:") { len = v.trim().parse().unwrap_or(0); } }
                let mut buf = vec![0u8; len]; if r.read_exact(&mut buf).is_err() { me.ended(&key2, &s2, info.label, &tx2); return }
                let Ok(m) = serde_json::from_slice::<Value>(&buf) else { continue };
                // from a server on another Mac: its file URIs are that Mac's files here (text that mentions a path is left as it is)
                let m = match &rid { Some(id) => map_uris(m, &|u| u.strip_prefix("file:///").map(|r| format!("file:///tern-remote/{id}/{r}"))), None => m };
                let method = m["method"].as_str().unwrap_or("");
                if let (Some(id), "") = (m["id"].as_i64(), method) { // a response
                    if let Some(w) = pending.lock().unwrap().remove(&id) { let _ = w.send(if m.get("error").is_some() { Err(m["error"]["message"].as_str().unwrap_or("error").to_string()) } else { Ok(m["result"].clone()) }); }
                    continue
                }
                if method == "textDocument/publishDiagnostics" { if let Ok(p) = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(m["params"].clone()) { let _ = tx2.unbounded_send(Event::Diagnostics(p.uri.to_string(), p.diagnostics)); } continue }
                if m.get("id").is_some() { // a request from the server: answer what a simple client answers
                    let Some(s) = s2.upgrade() else { return };
                    let result = match method { "workspace/configuration" => json!(m["params"]["items"].as_array().map(|a| a.iter().map(|_| Value::Null).collect::<Vec<_>>()).unwrap_or_default()), "workspace/workspaceFolders" => Value::Null, _ => Value::Null };
                    s.send(json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
                }
            }
        });
        let root_uri = format!("file://{}", enc(root));
        let caps = json!({
            "textDocument": {
                "synchronization": {"didSave": true, "dynamicRegistration": false},
                "completion": {"completionItem": {"snippetSupport": false, "documentationFormat": ["markdown", "plaintext"], "insertReplaceSupport": false}, "contextSupport": true},
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "definition": {"linkSupport": true},
                "publishDiagnostics": {"relatedInformation": false},
            },
            // Tern tells the server about files changed on disk (Claude, git, a terminal): see lsp_files::watch_for_server
            "workspace": {"workspaceFolders": true, "configuration": true, "didChangeWatchedFiles": {"dynamicRegistration": true}},
            "window": {"workDoneProgress": false, "showDocument": {"support": true}},
            "general": {"positionEncodings": ["utf-16"]},
        });
        let rx = srv.request("initialize", json!({"processId": if srv.remote.is_some() { Value::Null } else { json!(std::process::id()) }, "rootUri": root_uri, "rootPath": root, "workspaceFolders": [{"uri": root_uri, "name": root.rsplit('/').next().unwrap_or("")}], "capabilities": caps, "initializationOptions": init}));
        let (s3, tx3, key3, label, root3, group) = (Arc::downgrade(&srv), tx.clone(), key.clone(), info.label.to_string(), root.to_string(), info.group);
        std::thread::spawn(move || {
            match futures::executor::block_on(rx) {
                Ok(Ok(_)) => { let Some(s) = s3.upgrade() else { return };
                    s.notify("initialized", json!({}));
                    // a server here hears about changes on this disk; one on another machine from that machine (host.rs)
                    if s.remote.is_none() { let (a, b) = (s3.clone(), s3.clone()); super::lsp_files::watch_for_server(root3, group, move || a.upgrade().is_some_and(|s| !s.stopping.load(Ordering::Relaxed)), move |p| { if let Some(s) = b.upgrade() { s.notify("workspace/didChangeWatchedFiles", p); } }); }
                    drop(s);
                    let _ = tx3.unbounded_send(Event::Status(key3, label, Status::Running)); }
                Ok(Err(e)) => { let _ = tx3.unbounded_send(Event::Status(key3, label, Status::Error(e))); }
                Err(_) => {}
            }
        });
        self.servers.lock().unwrap().insert(key, srv.clone());
        srv
    }
    /// A server's output ended: it is forgotten (only this one: a newer one may run under its name already). Ended by
    /// itself (a crash) it starts again on the next request, unless it ended 3 times within 3 minutes.
    fn ended(&self, key: &str, srv: &std::sync::Weak<Server>, label: &str, tx: &UnboundedSender<Event>) {
        let crashed = srv.upgrade().is_some_and(|s| !s.stopping.load(Ordering::Relaxed));
        // the current one: its status goes too (a remote one stays "Starting" otherwise, and is never started again)
        let current = { let mut m = self.servers.lock().unwrap(); let c = m.get(key).is_some_and(|x| std::ptr::eq(Arc::as_ptr(x), srv.as_ptr())); if c { m.remove(key); } c };
        if current { self.status.lock().unwrap().remove(key); }
        if crashed {
            let n = { let mut c = self.crashes.lock().unwrap(); let v = c.entry(key.to_string()).or_default(); v.retain(|t| t.elapsed() < std::time::Duration::from_secs(180)); v.push(std::time::Instant::now()); v.len() };
            if n >= 3 {
                let st = Status::Error(format!("{label} stopped by itself {n} times in a few minutes"));
                self.since.lock().unwrap().insert(key.to_string(), std::time::Instant::now());
                self.status.lock().unwrap().insert(key.to_string(), (label.to_string(), st.clone()));
                let _ = tx.unbounded_send(Event::Status(key.to_string(), label.to_string(), st)); return
            }
        }
        let _ = tx.unbounded_send(Event::Status(key.to_string(), String::new(), Status::Stopped));
    }
    /// The running server for a file of any project (the deepest project folder that holds it).
    pub fn server_of(&self, path: &str) -> Option<Arc<Server>> {
        let g = lang_info(path)?.group;
        let m = self.servers.lock().unwrap();
        m.iter().filter(|(k, _)| k.rsplit_once("::").is_some_and(|(r, gr)| gr == g && path.starts_with(&format!("{}/", r.trim_end_matches('/'))))).max_by_key(|(k, _)| k.len()).map(|(_, s)| s.clone())
    }
    /// A file's tab closed: every server that has it open is told (didClose); it reads the file from disk again.
    pub fn closed(&self, path: &str) { let all: Vec<Arc<Server>> = self.servers.lock().unwrap().values().cloned().collect(); for s in all { s.close(path); } }
    /// Stop a project's servers (when it closes or sleeps), or all.
    pub fn stop_root(&self, root: Option<&str>) {
        let mut m = self.servers.lock().unwrap();
        let keys: Vec<String> = m.keys().filter(|k| root.is_none_or(|r| k.starts_with(&format!("{r}::")))).cloned().collect();
        for k in keys { if let Some(s) = m.remove(&k) { s.stop(); self.status.lock().unwrap().remove(&k); } }
    }
}

/// A stand-in language server for tests (Python): answers like a simple real one and writes every message it gets
/// to `log` next to itself (one JSON line each: method, file, and the changes of didChangeWatchedFiles).
#[cfg(test)]
pub mod fake {
    pub const SCRIPT: &str = r#"#!/usr/bin/python3
import sys, json, os, re
from urllib.parse import quote, unquote
LOG = os.path.join(os.path.dirname(os.path.abspath(sys.argv[0])), 'log')
docs = {}; root = '/'
def read():
    n = 0
    while True:
        l = sys.stdin.buffer.readline()
        if not l: sys.exit(0)
        l = l.strip()
        if not l: break
        if l.lower().startswith(b'content-length:'): n = int(l.split(b':')[1])
    return json.loads(sys.stdin.buffer.read(n))
def send(m):
    b = json.dumps(m).encode(); sys.stdout.buffer.write(b'Content-Length: %d\r\n\r\n' % len(b) + b); sys.stdout.buffer.flush()
def log(m):
    with open(LOG, 'a') as f: f.write(json.dumps(m) + '\n')
def u16(s): return len(s.encode('utf-16-le')) // 2
def idx(line, col):
    n = 0
    for i, c in enumerate(line):
        if n >= col: return i
        n += 2 if ord(c) > 0xffff else 1
    return len(line)
def word(text, ln, col):
    l = text.split('\n')[ln]; i = idx(l, col); s = i; e = i
    while s > 0 and (l[s-1].isalnum() or l[s-1] == '_'): s -= 1
    while e < len(l) and (l[e].isalnum() or l[e] == '_'): e += 1
    return l[s:e]
def occ(text, w):
    out = []
    for n, l in enumerate(text.split('\n')):
        for m in re.finditer(r'(?<!\w)' + re.escape(w) + r'(?!\w)', l):
            out.append({'start': {'line': n, 'character': u16(l[:m.start()])}, 'end': {'line': n, 'character': u16(l[:m.end()])}})
    return out
def path(u): return unquote(u[len('file://'):])
def uri(p): return 'file://' + quote(p)
while True:
    m = read(); meth = m.get('method'); p = m.get('params') or {}
    td = p.get('textDocument') or {}
    log({'m': meth, 'uri': td.get('uri'), 'changes': p.get('changes') if meth == 'workspace/didChangeWatchedFiles' else None, 'text': td.get('text')})
    if meth == 'initialize':
        root = path(p['rootUri']); send({'jsonrpc': '2.0', 'id': m['id'], 'result': {'capabilities': {'definitionProvider': True, 'renameProvider': True, 'referencesProvider': True}}})
    elif meth == 'textDocument/didOpen':
        docs[td['uri']] = td['text']
        send({'jsonrpc': '2.0', 'method': 'textDocument/publishDiagnostics', 'params': {'uri': uri(path(td['uri'])), 'diagnostics': [{'range': {'start': {'line': 0, 'character': 0}, 'end': {'line': 0, 'character': 1}}, 'message': 'seen'}]}})
    elif meth == 'textDocument/didChange': docs[td['uri']] = p['contentChanges'][-1]['text']
    elif meth == 'textDocument/didClose': docs.pop(td['uri'], None)
    elif meth == 'test/crash': sys.exit(3)
    elif meth == 'exit': sys.exit(0)
    elif meth == 'textDocument/definition':
        w = word(docs.get(td['uri'], ''), p['position']['line'], p['position']['character']); res = []
        for u, t in docs.items():
            for n, l in enumerate(t.split('\n')):
                mm = re.search(r'(function|class)\s+' + re.escape(w) + r'(?!\w)', l)
                if w and mm: res.append({'uri': u, 'range': {'start': {'line': n, 'character': u16(l[:mm.end() - len(w)])}, 'end': {'line': n, 'character': u16(l[:mm.end()])}}})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': res})
    elif meth == 'textDocument/rename':
        w = word(docs.get(td['uri'], ''), p['position']['line'], p['position']['character']); ch = {}
        for u, t in docs.items():
            e = occ(t, w)
            if e: ch[u] = [{'range': r, 'newText': p['newName']} for r in e]
        for dp, _, fs in os.walk(root):
            for f in fs:
                full = os.path.join(dp, f)
                if f.endswith('.php') and not any(path(u) == full for u in docs):
                    e = occ(open(full, encoding='utf-8').read(), w)
                    if e: ch[uri(full)] = [{'range': r, 'newText': p['newName']} for r in e]
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': {'changes': ch}})
    elif meth == 'textDocument/references':
        w = word(docs.get(td['uri'], ''), p['position']['line'], p['position']['character'])
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': [{'uri': u, 'range': r} for u, t in docs.items() for r in occ(t, w)]})
    elif 'id' in m: send({'jsonrpc': '2.0', 'id': m['id'], 'result': None})
"#;
    /// The stand-in, in a folder of its own (its `log` there).
    pub fn server(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-fake-lsp-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let bin = d.join("fake-lsp"); std::fs::write(&bin, SCRIPT).unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        bin
    }
    /// What the stand-in got so far.
    pub fn log(bin: &std::path::Path) -> Vec<serde_json::Value> { std::fs::read_to_string(bin.with_file_name("log")).unwrap_or_default().lines().filter_map(|l| serde_json::from_str(l).ok()).collect() }
    pub fn wait(bin: &std::path::Path, what: &str, f: impl Fn(&[serde_json::Value]) -> bool) -> Vec<serde_json::Value> {
        for _ in 0..300 { let l = log(bin); if f(&l) { return l } std::thread::sleep(std::time::Duration::from_millis(30)); }
        panic!("the language server never got {what}: {:?}", log(bin))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uris_round_trip() {
        let p = "/Users/me/My Project/a%b.ts";
        assert_eq!(super::path_of(&super::uri_of(p)), p);
        assert_eq!(super::uri_of("/a/b.ts"), "file:///a/b.ts");
    }
    /// Audit 3.A: servers built on vscode-uri (TypeScript, Intelephense, Pyright) percent-encode `@`, `[`, `]` and
    /// non-ASCII; Tern decoded only `%20` and `%25`, so a definition in `node_modules/@types` opened a path that does
    /// not exist and diagnostics of `app/[id]/` or `~/Développement` files were dropped; Tern's own URIs for those were
    /// not valid URIs (⌘-click without a server did nothing there).
    #[test]
    fn uris_of_scoped_packages_brackets_and_accents() {
        for p in ["/w/node_modules/@types/react/index.d.ts", "/w/app/[id]/page.tsx", "/Users/me/Développement/shop/a.php", "/w/a b/c#d?.py", "/w/日本/x.rs"] {
            let u = uri_of(p);
            assert_eq!(path_of(&u), p, "{u}");
            let _: lsp_types::Uri = u.parse().unwrap_or_else(|e| panic!("{u} is not a valid URI: {e:?}"));
        }
        // what such servers send
        assert_eq!(path_of("file:///w/node_modules/%40types/react/index.d.ts"), "/w/node_modules/@types/react/index.d.ts");
        assert_eq!(path_of("file:///w/app/%5Bid%5D/page.tsx"), "/w/app/[id]/page.tsx");
        assert_eq!(path_of("file:///Users/me/D%C3%A9veloppement/a.php"), "/Users/me/Développement/a.php");
        assert_eq!(path_of("file:///w/d%c3%a9v/a.php"), "/w/dév/a.php", "lower-case hex too");
        assert_eq!(path_of("file://localhost/w/a.php"), "/w/a.php");
        assert_eq!(path_of("file:///tern-remote/abc/w/%5Bid%5D/a.ts"), crate::core::remote::join("abc", "/w/[id]/a.ts"));
    }
    /// Audit 3.B / 3.C / 3.D: a server that crashed starts again on the next request (and keeps crashing → it says
    /// so), a closed file is closed in it, and a file made on disk by someone else (Claude, git) reaches it.
    #[test]
    fn a_server_comes_back_hears_closes_and_changes_on_disk() {
        let bin = fake::server("hub");
        let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
        std::fs::write(&a, "<?php\nfunction greet() {}\n").unwrap();
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone());
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let srv = hub.server(&root, &a, &tx).expect("started");
        srv.sync(&a, "php", "<?php\nfunction greet() {}\n");
        let running = |rx: &mut futures::channel::mpsc::UnboundedReceiver<Event>| { for _ in 0..300 { while let Ok(Some(e)) = rx.try_next() { if let Event::Status(_, _, Status::Running) = e { return true } } std::thread::sleep(std::time::Duration::from_millis(20)); } false };
        assert!(running(&mut rx));
        // made outside Tern
        std::thread::sleep(std::time::Duration::from_millis(700));
        let made = format!("{root}/NewClass.php"); std::fs::write(&made, "<?php class NewClass {}\n").unwrap();
        fake::wait(&bin, "the new file", |l| l.iter().any(|m| m["m"] == "workspace/didChangeWatchedFiles" && m["changes"].to_string().contains("NewClass.php")));
        // a tab closes
        hub.closed(&a);
        fake::wait(&bin, "didClose", |l| l.iter().any(|m| m["m"] == "textDocument/didClose" && m["uri"].as_str().is_some_and(|u| path_of(u) == a)));
        // it crashes: the next request starts it again
        srv.notify("test/crash", Value::Null); drop(srv);
        for _ in 0..200 { if hub.servers.lock().unwrap().is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert!(hub.servers.lock().unwrap().is_empty(), "the crashed server is forgotten");
        let again = hub.server(&root, &a, &tx).expect("started again");
        assert!(running(&mut rx));
        assert_eq!(fake::log(&bin).iter().filter(|m| m["m"] == "initialize").count(), 2);
        // a third crash in a few minutes: left alone, and said
        again.notify("test/crash", Value::Null); drop(again);
        for _ in 0..200 { if hub.servers.lock().unwrap().is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        let third = hub.server(&root, &a, &tx).expect("third start"); assert!(running(&mut rx));
        third.notify("test/crash", Value::Null); drop(third);
        let mut said = false;
        for _ in 0..300 { while let Ok(Some(e)) = rx.try_next() { if let Event::Status(_, _, Status::Error(m)) = e { said = m.contains("stopped by itself"); } } if said { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert!(said, "keeps crashing: said in the status bar");
        assert!(hub.server(&root, &a, &tx).is_none(), "not started a fourth time at once");
        hub.stop_root(None);
        let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// Audit 3.K: Settings looked for every server (rustup for Rust, ~45 ms) at every redraw.
    #[test]
    fn settings_looks_for_servers_once_in_a_while() {
        let root = std::env::temp_dir().join(format!("tern-lsp-look-{}", std::process::id())).to_string_lossy().to_string();
        let n0 = LOOKED.with(|c| c.get());
        for _ in 0..30 { for l in ["php", "ts", "py", "rs"] { let _ = missing_cached(l, &root); } }
        assert_eq!(LOOKED.with(|c| c.get()) - n0, 4, "once per language, not once per redraw");
    }
}

#[cfg(test)]
mod live {
    use super::*;
    /// A real Pyright: diagnostics arrive, hover, completion and go-to-definition answer.
    #[test]
    fn pyright_answers_like_in_the_editor() {
        let root = std::env::temp_dir().join(format!("tern-lsp-{}", std::process::id())); let _ = std::fs::remove_dir_all(&root); std::fs::create_dir_all(&root).unwrap();
        let r = root.to_string_lossy().to_string();
        if server_for("py", &r).is_err() { eprintln!("pyright not installed here"); return }
        let f = root.join("a.py"); let text = "def greet(name: str) -> str:\n    return 'hi ' + name\n\nx = greet('a')\ny: int = 'oops'\nx.upp\n";
        std::fs::write(&f, text).unwrap(); let path = f.to_string_lossy().to_string();
        let hub = Arc::new(Hub::default()); let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let srv = hub.server(&r, &path, &tx).expect("started");
        srv.sync(&path, "python", text);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let mut diags = None; let mut running = false;
        while std::time::Instant::now() < deadline && (diags.is_none() || !running) {
            match rx.try_next() { Ok(Some(Event::Diagnostics(u, d))) if u.ends_with("a.py") && !d.is_empty() => diags = Some(d), Ok(Some(Event::Status(_, _, Status::Running))) => running = true, Ok(Some(_)) => {}, _ => std::thread::sleep(std::time::Duration::from_millis(100)) }
        }
        let d = diags.expect("diagnostics arrived");
        assert!(d.iter().any(|x| x.range.start.line == 4), "the bad assignment is flagged: {d:?}");
        let at = |line: u32, ch: u32, m: &str, extra: Value| { let mut p = json!({"textDocument": {"uri": uri_of(&path)}, "position": {"line": line, "character": ch}}); if let (Some(o), Some(e)) = (p.as_object_mut(), extra.as_object()) { for (k, v) in e { o.insert(k.clone(), v.clone()); } } futures::executor::block_on(srv.request(m, p)).unwrap().unwrap() };
        let hover = at(3, 5, "textDocument/hover", json!({}));
        assert!(hover.to_string().contains("greet"), "hover: {hover}");
        let def = at(3, 5, "textDocument/definition", json!({}));
        assert!(def.to_string().contains("a.py") && def.to_string().contains("\"line\":0"), "definition: {def}");
        let comp = at(5, 5, "textDocument/completion", json!({"context": {"triggerKind": 1}}));
        assert!(comp.to_string().contains("upper"), "completion offers str methods");
        eprintln!("LIVE-OK diags={} hover={} def={}", d.len(), hover.to_string().chars().take(80).collect::<String>(), def.to_string().chars().take(80).collect::<String>());
        hub.stop_root(None);
    }
}
