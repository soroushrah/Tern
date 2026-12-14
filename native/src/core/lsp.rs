//! Language servers, like today's Tern (extras.rs server_for/lsp_install + lsp.ts): Intelephense, the TypeScript
//! server, Pyright and rust-analyzer, found in ~/.tern/servers, the project's node_modules or PATH. One server per
//! project and language group; it gets the open files and answers completion, hover, go-to-definition; its
//! diagnostics are shown in the editor.
use futures::channel::{mpsc::UnboundedSender, oneshot};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy)]
pub struct Lang { pub lang: &'static str, pub lang_id: &'static str, pub group: &'static str, pub label: &'static str }
/// A file's language server (core/lsp_recipes.rs): its language id, its group (one server per project and group),
/// the server's name. `lang` is the group (what the other machine is asked for).
pub fn lang_info(path: &str) -> Option<Lang> {
    let (lang_id, group) = super::lsp_recipes::lang_of(path)?;
    let r = super::lsp_recipes::recipe(group)?;
    Some(Lang { lang: group, lang_id, group, label: r.label })
}
/// A server of another group a file is also given (Laravel LSP for PHP files in a Laravel project).
pub fn extra_info(root: &str, path: &str) -> Vec<Lang> {
    let Some(base) = lang_info(path) else { return vec![] };
    super::lsp_recipes::extra_groups(root, path).into_iter().filter_map(|g| super::lsp_recipes::recipe(g).map(|r| Lang { lang: g, lang_id: base.lang_id, group: g, label: r.label })).collect()
}
/// The groups whose servers run (Settings → Language servers): every recipe's.
pub fn groups() -> impl Iterator<Item = &'static str> { super::lsp_recipes::RECIPES.iter().map(|r| r.group) }
/// (program, args) or Err("not-installed:<label>")
#[allow(dead_code)]
pub fn server_for(lang: &str, root: &str) -> Result<(PathBuf, Vec<String>), String> {
    #[cfg(test)] LOOKED.with(|c| c.set(c.get() + 1));
    super::lsp_recipes::find(lang, root, "").map(|s| (s.bin, s.args))
}
/// For Settings → Language servers: what is missing for a language (None: installed), remembered for a few seconds
/// (looking runs `rustup which` for Rust: never on every redraw).
#[allow(dead_code)]
pub fn missing_cached(lang: &str, root: &str) -> Option<String> {
    static SEEN: Mutex<Option<HashMap<(String, String), (std::time::Instant, Option<String>)>>> = Mutex::new(None);
    let k = (lang.to_string(), root.to_string());
    if let Some((t, v)) = SEEN.lock().unwrap().as_ref().and_then(|m| m.get(&k).cloned()) { if t.elapsed() < std::time::Duration::from_secs(10) { return v } }
    let v = server_for(lang, root).err();
    SEEN.lock().unwrap().get_or_insert_with(HashMap::new).insert(k, (std::time::Instant::now(), v.clone()));
    v
}
#[cfg(test)] thread_local! { /** how often this thread looked for a server (tests) */ pub static LOOKED: std::cell::Cell<i64> = const { std::cell::Cell::new(0) }; }
/// The value of a dotted section (`basedpyright.analysis`) of a server's settings (null when it has none).
pub fn section(settings: &Value, sec: Option<&str>) -> Value {
    let Some(sec) = sec.filter(|s| !s.is_empty()) else { return settings.clone() };
    let mut v = settings;
    for k in sec.split('.') { match v.get(k) { Some(x) => v = x, None => return Value::Null } }
    v.clone()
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
pub enum Status { Starting, Running, Missing(String), Error(String), Stopped,
    /// being set up by Tern where the project is (its step)
    Installing(String),
    /// turned off in Settings, or not needed in this project (Laravel LSP without artisan): nothing to show
    Off }

/// (uri, diagnostics) / (key, label, status) / a workspace edit a server asks the editor to make (`workspace/applyEdit`)
pub enum Event { Diagnostics(String, Vec<lsp_types::Diagnostic>), Status(String, String, Status), ApplyEdit(Value) }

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
    /// its group, and the process id of a server here (its memory is shown)
    pub group: &'static str,
    pub pid: Option<u32>,
    /// what it said it can do (`initialize`'s capabilities)
    pub caps: Mutex<Value>,
    /// its settings (answers to `workspace/configuration`)
    settings: Value,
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
    /// Whether it said it can do something (`documentFormattingProvider`, `codeActionProvider`…).
    pub fn can(&self, cap: &str) -> bool { let c = self.caps.lock().unwrap(); !c[cap].is_null() && c[cap] != false }
    /// A server on another machine: (its machine's ID, Tern's process id for it there).
    pub fn remote(&self) -> Option<&(String, String)> { self.remote.as_ref() }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        let _ = self.request("shutdown", Value::Null); self.notify("exit", Value::Null);
        if let Some(c) = self.child.lock().unwrap().as_mut() { let _ = c.kill(); }
        if let Some((_, tid)) = &self.remote { super::remote::proc_kill(tid); }
    }
}

#[derive(Default)]
pub struct Hub { pub servers: Mutex<HashMap<String, Arc<Server>>>, pub status: Mutex<HashMap<String, (String, Status)>>, pub off: std::sync::atomic::AtomicBool,
    /// groups turned off in Settings → Language servers
    pub off_groups: Mutex<std::collections::HashSet<String>>,
    /// set a missing server up by itself, the first time a file of its language opens (the app: on; tests: off)
    pub auto_install: std::sync::atomic::AtomicBool,
    /// installs started by themselves this session, per project and group: None while running or once done, the time
    /// it failed otherwise (tried again by itself after INSTALL_RETRY, at the next file of that language)
    installs: Mutex<HashMap<String, Option<std::time::Instant>>>,
    /// the problems of each server (errors, warnings), kept as diagnostics come: the status bar reads these
    counts: Mutex<HashMap<String, (usize, usize)>>,
    /// each project's JDK (Settings → Editor; jdtls runs with it)
    pub java_home: Mutex<HashMap<String, String>>,
    /// the diagnostics of every file, per server (the Problems list; an editor shows all of a file's)
    pub diags: Mutex<HashMap<String, HashMap<String, Vec<lsp_types::Diagnostic>>>>,
    /// when a server was found missing or failed to start (it is looked for again after a while: installed meanwhile,
    /// the other machine back)
    since: Mutex<HashMap<String, std::time::Instant>>,
    /// when each server ended by itself lately (a crash): started again, unless it keeps crashing
    crashes: Mutex<HashMap<String, Vec<std::time::Instant>>>,
    /// requests waiting for a server being started (they get it when it runs; dropped when it fails)
    waiting: Mutex<HashMap<String, Vec<oneshot::Sender<Arc<Server>>>>>,
    /// tests: this program stands in for every language's server (also with `off`)
    #[cfg(test)] pub test_bin: Mutex<Option<PathBuf>>,
}
/// A server for a request: running now, or on its way (started in the background; the receiver gets it when it runs,
/// or is cancelled when it fails).
pub enum Soon { Now(Arc<Server>), Later(oneshot::Receiver<Arc<Server>>) }
impl Soon {
    pub async fn get(self) -> Option<Arc<Server>> { match self { Soon::Now(s) => Some(s), Soon::Later(rx) => rx.await.ok() } }
}
/// Whether Tern can set a group's server up (else the user installs it: Kotlin).
pub fn installable(group: &str) -> bool { super::lsp_recipes::recipe(group).is_some_and(|r| !matches!(r.install, super::lsp_recipes::Install::Manual(_))) }
/// How long "not installed" is believed before the server is looked for again.
const MISSING_RETRY: std::time::Duration = std::time::Duration::from_secs(30);
/// How long a server that failed to start (or kept crashing) is left alone.
const ERROR_RETRY: std::time::Duration = std::time::Duration::from_secs(120);
/// How long after a failed set-up the next file of its language tries it again (Install / Try again: at once).
pub const INSTALL_RETRY: std::time::Duration = std::time::Duration::from_secs(60);
/// Whether a missing server may be set up by itself now: the first time this session, or again a while after its
/// set-up failed (a network that was down, a runtime installed since); never twice at once. Marks it as started.
fn may_auto_install(installs: &mut HashMap<String, Option<std::time::Instant>>, key: &str, retry: std::time::Duration) -> bool {
    match installs.get(key) {
        None => { installs.insert(key.to_string(), None); true }
        Some(Some(t)) if t.elapsed() >= retry => { installs.insert(key.to_string(), None); true }
        _ => false,
    }
}
/// A server's (errors, warnings) in a list of diagnostics (no severity counts as an error, as the Problems list sorts).
fn sev_counts(v: &[lsp_types::Diagnostic]) -> (usize, usize) {
    v.iter().fold((0, 0), |(e, w), d| match d.severity { Some(lsp_types::DiagnosticSeverity::WARNING) => (e, w + 1), Some(lsp_types::DiagnosticSeverity::INFORMATION) | Some(lsp_types::DiagnosticSeverity::HINT) => (e, w), _ => (e + 1, w) })
}

impl Hub {
    /// The server for a file (started on first use), or None when the language has none or it is not installed.
    pub fn server(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Option<Arc<Server>> {
        let info = lang_info(path)?;
        self.server_group(root, info, tx)
    }
    /// The other servers a file is given, running (started on first use): Laravel LSP for a Laravel project's PHP.
    pub fn extras(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Vec<Arc<Server>> {
        let list = if super::remote::is_remote(root) { self.remote_extras(root, path) } else { extra_info(root, path) };
        list.into_iter().filter_map(|i| self.server_group(root, i, tx)).collect()
    }
    /// A project on another machine: which other servers its files get is asked there once (in the background).
    fn remote_extras(self: &Arc<Self>, root: &str, path: &str) -> Vec<Lang> {
        static KNOWN: Mutex<Option<HashMap<String, Option<Vec<String>>>>> = Mutex::new(None);
        let Some(base) = lang_info(path) else { return vec![] };
        if base.group != "php" { return vec![] }
        let mut g = KNOWN.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
        match m.get(root) {
            Some(Some(v)) => v.iter().filter_map(|x| super::lsp_recipes::recipe(x)).map(|r| Lang { lang: r.group, lang_id: base.lang_id, group: r.group, label: r.label }).collect(),
            Some(None) => vec![],
            None => {
                m.insert(root.to_string(), None);
                let (r, p) = (root.to_string(), path.to_string());
                std::thread::spawn(move || { let v = super::remote::call_as::<Vec<String>>(&r, "lsp_extras", json!({"root": r, "path": p})).unwrap_or_default(); KNOWN.lock().unwrap().get_or_insert_with(HashMap::new).insert(r, Some(v)); });
                vec![]
            }
        }
    }
    /// The server of a group for a project (started on first use; set up first when missing and Tern may).
    pub fn server_group(self: &Arc<Self>, root: &str, info: Lang, tx: &UnboundedSender<Event>) -> Option<Arc<Server>> { self.start(root, info, tx, false) }
    fn start(self: &Arc<Self>, root: &str, info: Lang, tx: &UnboundedSender<Event>, force: bool) -> Option<Arc<Server>> {
        let key = format!("{root}::{}", info.group);
        if let Some(s) = self.servers.lock().unwrap().get(&key) { return Some(s.clone()) }
        #[cfg(test)] let test_bin = self.test_bin.lock().unwrap().clone();
        #[cfg(not(test))] let test_bin: Option<PathBuf> = None;
        if self.off.load(Ordering::Relaxed) && test_bin.is_none() { return None } // UI tests: no outside processes
        // turned off in Settings
        if self.off_groups.lock().unwrap().contains(info.group) {
            let mut st = self.status.lock().unwrap();
            if !matches!(st.get(&key).map(|x| &x.1), Some(Status::Off)) { st.insert(key.clone(), (info.label.to_string(), Status::Off)); drop(st); let _ = tx.unbounded_send(Event::Status(key, info.label.to_string(), Status::Off)); }
            return None
        }
        // missing or failed: looked for again after a while (installed meanwhile with brew or npm, the other Mac back)
        if let Some((_, st)) = self.status.lock().unwrap().get(&key) {
            let failed_setup = self.installs.lock().unwrap().get(&key).is_some_and(|t| t.is_some());
            let wait = match st { Status::Missing(_) => MISSING_RETRY, Status::Error(_) if failed_setup => INSTALL_RETRY, Status::Error(_) => ERROR_RETRY, Status::Off => std::time::Duration::from_secs(600), _ => std::time::Duration::ZERO };
            if !wait.is_zero() && self.since.lock().unwrap().get(&key).is_none_or(|t| t.elapsed() < wait) { return None }
        }
        if matches!(self.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting | Status::Installing(_))) { return None }
        let set = |st: Status| { if matches!(st, Status::Missing(_) | Status::Error(_) | Status::Off) { self.since.lock().unwrap().insert(key.clone(), std::time::Instant::now()); } self.status.lock().unwrap().insert(key.clone(), (info.label.to_string(), st.clone())); let _ = tx.unbounded_send(Event::Status(key.clone(), info.label.to_string(), st)); };
        set(Status::Starting);
        // looked for, set up when missing, and started in the background (looking runs `rustup which` for Rust, ~45
        // ms; starting spawns a process; setting up downloads): never on the window's thread, which asks at every
        // hover and completion; the open files are given to it when it runs (Status::Running)
        let (me, root, tx, label) = (self.clone(), root.to_string(), tx.clone(), info.label);
        let remote = super::remote::is_remote(&root);
        let java = self.java_home.lock().unwrap().get(&root).cloned().unwrap_or_default();
        std::thread::spawn(move || {
            let st = |s: Status| { if matches!(s, Status::Missing(_) | Status::Error(_) | Status::Off) { me.since.lock().unwrap().insert(key.clone(), std::time::Instant::now()); } me.status.lock().unwrap().insert(key.clone(), (label.to_string(), s.clone())); me.fail_waiters(&key); let _ = tx.unbounded_send(Event::Status(key.clone(), label.to_string(), s)); };
            // (stopped meanwhile: the project closed)
            let still = || matches!(me.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting | Status::Installing(_)));
            let look = || -> Result<super::lsp_recipes::Start, String> {
                if let Some(b) = &test_bin { return Ok(super::lsp_recipes::Start { bin: b.clone(), ..Default::default() }) }
                if !remote { return super::lsp_recipes::find(info.group, &root, &java) }
                let v = super::remote::call(&root, "lsp_server", json!({"lang": info.lang, "root": root, "java_home": java}))?;
                Ok(super::lsp_recipes::Start { bin: PathBuf::from(v[0].as_str().unwrap_or_default()), args: v[1].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(), init: Some(v[2].clone()).filter(|x| !x.is_null()), settings: v.get(3).cloned().unwrap_or(Value::Null), env: vec![] })
            };
            let mut found = look();
            // missing: set up where the project is, once per session by itself (Install in the status bar or Settings again)
            if let Err(e) = &found {
                // (0.8.5: a big download is asked first, the window's card "Set up … support?")
                let auto = me.auto_install.load(Ordering::Relaxed) && super::lsp_recipes::big_download(info.group).is_none();
                if e.starts_with("not-installed") && installable(info.group) && (force || (auto && may_auto_install(&mut me.installs.lock().unwrap(), &key, INSTALL_RETRY))) {
                    if force { me.installs.lock().unwrap().insert(key.clone(), None); }
                    match me.install_and_look(&root, info.group, &st, &still) {
                        Ok(()) => found = look(),
                        // an older Tern on the other machine cannot set servers up: missing, as before
                        Err(x) if x.contains("does not know") => {}
                        // stopped (the project closed): set up again by itself next time
                        Err(x) if x == "Stopped" => { me.installs.lock().unwrap().remove(&key); found = Err(x) }
                        // failed: Install / Try again at once, or the next file of the language after INSTALL_RETRY
                        Err(x) => { me.installs.lock().unwrap().insert(key.clone(), Some(std::time::Instant::now())); found = Err(x) }
                    }
                }
            }
            let start = match found {
                Ok(x) => x,
                Err(e) if e.starts_with("not-needed") => { st(Status::Off); return }
                // an older Tern on the other machine knows only PHP's, TypeScript's, Python's and Rust's
                Err(e) if remote && e.starts_with("no language server for") => { st(Status::Error(format!("The other machine runs an older Tern: update Tern there for {}", info.label))); return }
                Err(e) => { st(if e.contains("not-installed") { Status::Missing(e.split("not-installed:").nth(1).unwrap_or(&e).trim().to_string()) } else { Status::Error(e) }); return }
            };
            if !still() { me.fail_waiters(&key); return }
            if remote {
                // its group in the name: the other machine tells it about changes on its disk (`lsp-<group>-…`)
                let tid = format!("lsp-{}-{}", info.group, super::store::uid());
                let args: Vec<String> = start.args.clone();
                match super::remote::proc_open(&tid, &root, &start.bin.to_string_lossy(), &args) {
                    Ok((w, r)) => { let (id, _) = super::remote::split(&root).unwrap(); let host_root = super::remote::host_path(&root);
                        me.launch(key.clone(), info, Box::new(w), Box::new(r), None, Some((id.to_string(), tid)), &host_root, start.init, start.settings, &tx); }
                    Err(e) => st(Status::Error(e)),
                }
                return
            }
            let mut cmd = Command::new(&start.bin); cmd.args(&start.args).current_dir(&root).env("PATH", super::lsp_recipes::login_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
            for (k, v) in &start.env { cmd.env(k, v); }
            let mut child = match cmd.spawn() { Ok(c) => c, Err(e) => { st(Status::Error(e.to_string())); return } };
            let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { let _ = child.kill(); st(Status::Error("no pipes to the server".into())); return };
            // stopped (the project closed) while it was being looked for: not started after all
            if !still() { let _ = child.kill(); me.fail_waiters(&key); return }
            me.launch(key.clone(), info, Box::new(stdin), Box::new(stdout), Some(child), None, &root, start.init, start.settings, &tx);
        });
        None
    }
    /// Set a group's server up where the project is (here, or the other machine), its steps shown as the status.
    fn install_and_look(&self, root: &str, group: &str, st: &dyn Fn(Status), still: &dyn Fn() -> bool) -> Result<(), String> {
        let remote = super::remote::is_remote(root);
        let state = |start: bool| -> Result<super::lsp_recipes::InstallState, String> {
            if !remote { return if start { super::lsp_recipes::install_start(group) } else { Ok(super::lsp_recipes::install_state(group)) } }
            super::remote::call_as(root, if start { "lsp_install" } else { "lsp_install_state" }, json!({"group": group}))
        };
        let mut s = state(true)?;
        let t0 = std::time::Instant::now();
        loop {
            match s.state.as_str() { "done" => return Ok(()), "failed" => return Err(s.error.unwrap_or_else(|| "The set-up failed".into())), "none" => return Err("The set-up did not start".into()), _ => {} }
            if !still() { if !remote { super::lsp_recipes::install_cancel(group); } else { let _ = super::remote::call(root, "lsp_install_cancel", json!({"group": group})); } return Err("Stopped".into()) }
            if t0.elapsed() > std::time::Duration::from_secs(900) { if !remote { super::lsp_recipes::install_cancel(group); } else { let _ = super::remote::call(root, "lsp_install_cancel", json!({"group": group})); } return Err("The set-up took more than 15 minutes".into()) }
            st(Status::Installing(s.step.clone()));
            std::thread::sleep(std::time::Duration::from_millis(400));
            s = state(false)?;
        }
    }
    /// Set a server up now (Install in the status bar or Settings): tried again even after it failed, and started
    /// once it is there.
    pub fn install_now(self: &Arc<Self>, root: &str, info: Lang, tx: &UnboundedSender<Event>) {
        let key = format!("{root}::{}", info.group);
        self.status.lock().unwrap().remove(&key); self.since.lock().unwrap().remove(&key); self.installs.lock().unwrap().remove(&key);
        let _ = self.start(root, info, tx, true);
    }
    /// The server for a file, or the promise of it while it is being started (None: there is none). Never waits.
    pub fn server_soon(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Option<Soon> {
        if let Some(s) = self.server(root, path, tx) { return Some(Soon::Now(s)) }
        let key = format!("{root}::{}", lang_info(path)?.group);
        // (in this order with launch and the failures: a server that runs or fails meanwhile is never missed)
        let mut w = self.waiting.lock().unwrap();
        if let Some(s) = self.servers.lock().unwrap().get(&key) { return Some(Soon::Now(s.clone())) }
        if !matches!(self.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting)) { return None }
        let (stx, srx) = oneshot::channel(); w.entry(key).or_default().push(stx);
        Some(Soon::Later(srx))
    }
    /// A start failed: the requests waiting for it hear it (after its status is set).
    fn fail_waiters(&self, key: &str) { self.waiting.lock().unwrap().remove(key); }
    /// Whether a server for this file's language is being looked for or started (asked for, not running yet).
    pub fn starting(&self, root: &str, path: &str) -> bool {
        let Some(info) = lang_info(path) else { return false };
        let key = format!("{root}::{}", info.group);
        !self.servers.lock().unwrap().contains_key(&key) && matches!(self.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting | Status::Installing(_)))
    }
    /// Talk to a started server: read its messages, initialize it, and keep it.
    #[allow(clippy::too_many_arguments)]
    fn launch(self: &Arc<Self>, key: String, info: Lang, stdin: Box<dyn Write + Send>, stdout: Box<dyn Read + Send>, child: Option<Child>, remote: Option<(String, String)>, root: &str, init: Option<Value>, settings: Value, tx: &UnboundedSender<Event>) -> Arc<Server> {
        let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>> = Default::default();
        let rid = remote.as_ref().map(|r| r.0.clone());
        let pid = child.as_ref().map(|c| c.id());
        let srv = Arc::new(Server { stdin: Mutex::new(stdin), child: Mutex::new(child), remote, next: AtomicI64::new(1), pending: pending.clone(), docs: Default::default(), label: info.label, stopping: Default::default(), group: info.group, pid, caps: Mutex::new(Value::Null), settings });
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
                if method == "textDocument/publishDiagnostics" { if let Ok(p) = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(m["params"].clone()) {
                    // kept per server (the Problems list; a file with two servers shows both's)
                    me.set_diags(&path_of(p.uri.as_str()), &key2, p.diagnostics.clone());
                    let _ = tx2.unbounded_send(Event::Diagnostics(p.uri.to_string(), p.diagnostics)); } continue }
                if m.get("id").is_some() { // a request from the server: answer what a simple client answers
                    let Some(s) = s2.upgrade() else { return };
                    let result = match method {
                        // its settings, section by section (basedpyright asks for "python" and gets the virtualenv)
                        "workspace/configuration" => json!(m["params"]["items"].as_array().map(|a| a.iter().map(|it| section(&s.settings, it["section"].as_str())).collect::<Vec<_>>()).unwrap_or_default()),
                        // a code action's command asks the editor to change files (applied there, like a rename's edits)
                        "workspace/applyEdit" => { let _ = tx2.unbounded_send(Event::ApplyEdit(m["params"]["edit"].clone())); json!({"applied": true}) }
                        _ => Value::Null };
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
                "typeDefinition": {"linkSupport": true},
                "formatting": {"dynamicRegistration": false},
                "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["", "quickfix", "refactor", "refactor.extract", "refactor.inline", "refactor.rewrite", "source", "source.organizeImports", "source.fixAll"]}}, "resolveSupport": {"properties": ["edit"]}, "dataSupport": true, "isPreferredSupport": true},
                "publishDiagnostics": {"relatedInformation": false},
            },
            // Tern tells the server about files changed on disk (Claude, git, a terminal): see lsp_files::watch_for_server
            "workspace": {"workspaceFolders": true, "configuration": true, "applyEdit": true, "workspaceEdit": {"documentChanges": true}, "didChangeWatchedFiles": {"dynamicRegistration": true}},
            "window": {"workDoneProgress": false, "showDocument": {"support": true}},
            "general": {"positionEncodings": ["utf-16"]},
        });
        let rx = srv.request("initialize", json!({"processId": if srv.remote.is_some() { Value::Null } else { json!(std::process::id()) }, "rootUri": root_uri, "rootPath": root, "workspaceFolders": [{"uri": root_uri, "name": root.rsplit('/').next().unwrap_or("")}], "capabilities": caps, "initializationOptions": init}));
        let (s3, tx3, key3, label, root3, group) = (Arc::downgrade(&srv), tx.clone(), key.clone(), info.label.to_string(), root.to_string(), info.group);
        std::thread::spawn(move || {
            match futures::executor::block_on(rx) {
                Ok(Ok(v)) => { let Some(s) = s3.upgrade() else { return };
                    *s.caps.lock().unwrap() = v["capabilities"].clone();
                    s.notify("initialized", json!({}));
                    if !s.settings.is_null() { s.notify("workspace/didChangeConfiguration", json!({"settings": s.settings})); }
                    // a server here hears about changes on this disk; one on another machine from that machine (host.rs)
                    if s.remote.is_none() { let (a, b) = (s3.clone(), s3.clone()); super::lsp_files::watch_for_server(root3, group, move || a.upgrade().is_some_and(|s| !s.stopping.load(Ordering::Relaxed)), move |p| { if let Some(s) = b.upgrade() { s.notify("workspace/didChangeWatchedFiles", p); } }); }
                    drop(s);
                    let _ = tx3.unbounded_send(Event::Status(key3, label, Status::Running)); }
                Ok(Err(e)) => { let _ = tx3.unbounded_send(Event::Status(key3, label, Status::Error(e))); }
                Err(_) => {}
            }
        });
        self.servers.lock().unwrap().insert(key.clone(), srv.clone());
        // the requests that waited for it
        for w in self.waiting.lock().unwrap().remove(&key).unwrap_or_default() { let _ = w.send(srv.clone()); }
        srv
    }
    /// A server's output ended: it is forgotten (only this one: a newer one may run under its name already). Ended by
    /// itself (a crash) it starts again on the next request, unless it ended 3 times within 3 minutes.
    fn ended(&self, key: &str, srv: &std::sync::Weak<Server>, label: &str, tx: &UnboundedSender<Event>) {
        let crashed = srv.upgrade().is_some_and(|s| !s.stopping.load(Ordering::Relaxed));
        // the current one: its status goes too (a remote one stays "Starting" otherwise, and is never started again)
        let current = { let mut m = self.servers.lock().unwrap(); let c = m.get(key).is_some_and(|x| std::ptr::eq(Arc::as_ptr(x), srv.as_ptr())); if c { m.remove(key); } c };
        if current { self.status.lock().unwrap().remove(key); self.forget_diags(key); }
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
    /// A server's problems leave the list with it.
    fn forget_diags(&self, key: &str) { let mut d = self.diags.lock().unwrap(); d.retain(|_, f| { f.remove(key); !f.is_empty() }); self.counts.lock().unwrap().remove(key); }
    /// A file's diagnostics from one server (`key`: "<root>::<group>"), and that server's counts kept with them (only
    /// files in its project count, as in the Problems list).
    pub fn set_diags(&self, path: &str, key: &str, diags: Vec<lsp_types::Diagnostic>) {
        let mut d = self.diags.lock().unwrap();
        let inside = key.rsplit_once("::").is_some_and(|(r, _)| path.starts_with(&format!("{}/", r.trim_end_matches('/'))));
        let old = d.get(path).and_then(|f| f.get(key)).map(|v| sev_counts(v)).unwrap_or((0, 0));
        let new = sev_counts(&diags);
        if diags.is_empty() { if let Some(f) = d.get_mut(path) { f.remove(key); if f.is_empty() { d.remove(path); } } } else { d.entry(path.to_string()).or_default().insert(key.to_string(), diags); }
        if inside { let mut c = self.counts.lock().unwrap(); let e = c.entry(key.to_string()).or_default(); e.0 = (e.0 + new.0).saturating_sub(old.0); e.1 = (e.1 + new.1).saturating_sub(old.1); }
    }
    /// The project's (errors, warnings), from the counts kept as diagnostics came (nothing copied or sorted).
    pub fn problem_counts(&self, root: &str) -> (usize, usize) {
        let pre = format!("{root}::");
        self.counts.lock().unwrap().iter().filter(|(k, _)| k.starts_with(&pre)).fold((0, 0), |a, (_, c)| (a.0 + c.0, a.1 + c.1))
    }
    /// Every problem the project's servers reported, by file (files in order, errors first in each).
    pub fn problems(&self, root: &str) -> Vec<(String, Vec<lsp_types::Diagnostic>)> {
        let pre = format!("{}/", root.trim_end_matches('/'));
        let d = self.diags.lock().unwrap();
        let mut out: Vec<(String, Vec<lsp_types::Diagnostic>)> = d.iter().filter(|(p, _)| p.starts_with(&pre)).map(|(p, by)| {
            let mut all: Vec<lsp_types::Diagnostic> = by.iter().filter(|(k, _)| k.starts_with(&format!("{root}::"))).flat_map(|(_, v)| v.iter().cloned()).collect();
            all.sort_by_key(|x| (x.severity.map(|s| match s { lsp_types::DiagnosticSeverity::ERROR => 0, lsp_types::DiagnosticSeverity::WARNING => 1, lsp_types::DiagnosticSeverity::INFORMATION => 2, _ => 3 }).unwrap_or(0), x.range.start.line));
            (p.clone(), all)
        }).filter(|(_, v)| !v.is_empty()).collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out
    }
    /// A file's problems from all its servers (what its editor underlines).
    pub fn file_diags(&self, path: &str) -> Vec<lsp_types::Diagnostic> { self.diags.lock().unwrap().get(path).map(|by| by.values().flat_map(|v| v.iter().cloned()).collect()).unwrap_or_default() }
    /// The servers running for a project: (key, server).
    pub fn running(&self, root: &str) -> Vec<(String, Arc<Server>)> {
        let pre = format!("{root}::");
        let mut v: Vec<(String, Arc<Server>)> = self.servers.lock().unwrap().iter().filter(|(k, _)| k.starts_with(&pre)).map(|(k, s)| (k.clone(), s.clone())).collect();
        v.sort_by(|a, b| a.0.cmp(&b.0)); v
    }
    /// Stop one server (Stop in the status bar's menu): it starts again when a file of its language asks.
    pub fn stop_key(&self, key: &str) {
        let s = self.servers.lock().unwrap().remove(key);
        if let Some(s) = s { s.stop(); }
        self.status.lock().unwrap().remove(key); self.forget_diags(key);
    }
    /// Stop a project's servers (when it closes or sleeps), or all.
    pub fn stop_root(&self, root: Option<&str>) {
        let mut m = self.servers.lock().unwrap();
        let keys: Vec<String> = m.keys().filter(|k| root.is_none_or(|r| k.starts_with(&format!("{r}::")))).cloned().collect();
        for k in keys { if let Some(s) = m.remove(&k) { s.stop(); self.status.lock().unwrap().remove(&k); self.forget_diags(&k); } }
        drop(m);
        // being started: not any more (the start sees it and does not go on)
        let mut st = self.status.lock().unwrap();
        let starting: Vec<String> = st.iter().filter(|(k, v)| root.is_none_or(|r| k.starts_with(&format!("{r}::"))) && v.1 == Status::Starting).map(|(k, _)| k.clone()).collect();
        for k in starting { st.remove(&k); }
        drop(st);
        let mut w = self.waiting.lock().unwrap(); w.retain(|k, _| !root.is_none_or(|r| k.starts_with(&format!("{r}::"))));
    }
}

/// Each server's memory (its resident size in KB, `ps` where it runs: this Mac, or one question per other machine).
/// Waits: not for the window's thread.
pub fn memory_of(list: &[Arc<Server>]) -> Vec<Option<u64>> {
    let mut out: Vec<Option<u64>> = list.iter().map(|s| s.pid.and_then(super::lsp_recipes::rss_kb)).collect();
    let mut far: HashMap<String, Vec<(usize, String)>> = HashMap::new();
    for (i, s) in list.iter().enumerate() { if let Some((id, tid)) = &s.remote { far.entry(id.clone()).or_default().push((i, tid.clone())); } }
    for (id, v) in far {
        let tids: Vec<&String> = v.iter().map(|x| &x.1).collect();
        if let Ok(kb) = super::remote::call_as::<Vec<Option<u64>>>(&super::remote::join(&id, "/"), "proc_rss", json!({"tids": tids})) { for ((i, _), k) in v.iter().zip(kb) { out[*i] = k; } }
    }
    out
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
        root = path(p['rootUri']); send({'jsonrpc': '2.0', 'id': m['id'], 'result': {'capabilities': {'definitionProvider': True, 'renameProvider': True, 'referencesProvider': True, 'codeActionProvider': True, 'documentFormattingProvider': True, 'typeDefinitionProvider': True}}})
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
    elif meth == 'textDocument/codeAction':
        # a quick fix for every `oops` on the asked lines: replace it with `fixed`
        t = docs.get(td['uri'], ''); r = p['range']; res = []
        for n, l in enumerate(t.split('\n')):
            if r['start']['line'] <= n <= r['end']['line']:
                for mm in re.finditer(r'oops', l):
                    rg = {'start': {'line': n, 'character': u16(l[:mm.start()])}, 'end': {'line': n, 'character': u16(l[:mm.end()])}}
                    res.append({'title': 'Replace oops with fixed', 'kind': 'quickfix', 'edit': {'changes': {td['uri']: [{'range': rg, 'newText': 'fixed'}]}}})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': res})
    elif meth == 'textDocument/formatting':
        # "formats" by trimming the spaces at the ends of lines
        t = docs.get(td['uri'], ''); ed = []
        for n, l in enumerate(t.split('\n')):
            if l != l.rstrip(): ed.append({'range': {'start': {'line': n, 'character': u16(l.rstrip())}, 'end': {'line': n, 'character': u16(l)}}, 'newText': ''})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': ed})
    elif meth == 'textDocument/typeDefinition':
        w = word(docs.get(td['uri'], ''), p['position']['line'], p['position']['character']); res = []
        for u, t in docs.items():
            for n, l in enumerate(t.split('\n')):
                mm = re.search(r'(interface|type)\s+(\w+)', l)
                if mm: res.append({'uri': u, 'range': {'start': {'line': n, 'character': u16(l[:mm.start(2)])}, 'end': {'line': n, 'character': u16(l[:mm.end(2)])}}})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': res[:1]})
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
    /// A set-up that failed is tried again: Install / Try again at once (install_now), and by itself at the next file
    /// of the language once INSTALL_RETRY has passed (it was never tried again by itself in that session); never twice
    /// at once.
    #[test]
    fn a_failed_setup_is_tried_again_after_a_while() {
        let mut m = HashMap::new(); let short = std::time::Duration::from_millis(30);
        assert!(may_auto_install(&mut m, "/p::php", short), "the first time");
        assert!(!may_auto_install(&mut m, "/p::php", short), "not while it runs (or once it is done)");
        m.insert("/p::php".into(), Some(std::time::Instant::now()));
        assert!(!may_auto_install(&mut m, "/p::php", short), "not right after it failed");
        std::thread::sleep(std::time::Duration::from_millis(40));
        assert!(may_auto_install(&mut m, "/p::php", short), "again after the wait");
        assert!(!may_auto_install(&mut m, "/p::php", short));
        assert!(may_auto_install(&mut m, "/q::php", short), "another project: its own");
    }
    /// The status bar's count comes from counts kept as diagnostics arrive (nothing copied or sorted per frame), and
    /// agrees with the Problems list: only the project's files, a file's newer list replacing its older one.
    #[test]
    fn problem_counts_are_kept_as_diagnostics_come() {
        let h = Hub::default();
        let d = |sev: Option<lsp_types::DiagnosticSeverity>| lsp_types::Diagnostic { severity: sev, message: "x".into(), ..Default::default() };
        use lsp_types::DiagnosticSeverity as S;
        h.set_diags("/p/a.ts", "/p::ts", vec![d(Some(S::ERROR)), d(Some(S::WARNING)), d(None), d(Some(S::HINT))]);
        h.set_diags("/p/b.ts", "/p::ts", vec![d(Some(S::WARNING))]);
        h.set_diags("/p/a.ts", "/p::css", vec![d(Some(S::ERROR))]);
        h.set_diags("/elsewhere/lib.d.ts", "/p::ts", vec![d(Some(S::ERROR))]);
        h.set_diags("/q/c.ts", "/q::ts", vec![d(Some(S::ERROR))]);
        let from_list = |root: &str| h.problems(root).iter().flat_map(|(_, v)| v.iter()).fold((0, 0), |(e, w), x| match x.severity { Some(S::WARNING) => (e, w + 1), Some(S::HINT) | Some(S::INFORMATION) => (e, w), _ => (e + 1, w) });
        assert_eq!(h.problem_counts("/p"), (3, 2)); assert_eq!(h.problem_counts("/p"), from_list("/p"));
        h.set_diags("/p/a.ts", "/p::ts", vec![d(Some(S::WARNING))]);
        assert_eq!(h.problem_counts("/p"), (1, 2)); assert_eq!(h.problem_counts("/p"), from_list("/p"));
        h.set_diags("/p/b.ts", "/p::ts", vec![]);
        assert_eq!(h.problem_counts("/p"), (1, 1));
        h.forget_diags("/p::css");
        assert_eq!(h.problem_counts("/p"), (0, 1)); assert_eq!(h.problem_counts("/q"), (1, 0));
    }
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
    /// The server for a file, once it runs (it is looked for and started in the background).
    pub fn started(hub: &Arc<Hub>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Option<Arc<Server>> {
        for _ in 0..500 { if let Some(s) = hub.server(root, path, tx) { return Some(s) } std::thread::sleep(std::time::Duration::from_millis(10)); }
        None
    }
    /// Review 0.8.2 #7 (REGRESSIONS #45): every hover and completion asks for its server on the window's thread; when it
    /// was missing (looked for again every 30 s: `rustup which` for Rust, ~45 ms) or failed (a process started every
    /// 2 minutes), that ran there, and typing stuttered. Looking and starting run in the background.
    #[test]
    fn a_server_is_looked_for_and_started_off_the_callers_thread() {
        let dir = std::env::temp_dir().join(format!("tern-lsp-bg-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string(); let f = format!("{root}/a.py");
        let hub = Arc::new(Hub::default()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let n0 = LOOKED.with(|c| c.get());
        let t0 = std::time::Instant::now();
        for _ in 0..50 { let _ = hub.server(&root, &f, &tx); }
        assert_eq!(LOOKED.with(|c| c.get()), n0, "never looked for on the caller's thread");
        assert!(t0.elapsed() < std::time::Duration::from_millis(50), "{:?}", t0.elapsed());
        // let the background look end (pyright may be installed here: then it starts, and is stopped)
        for _ in 0..1000 { if !hub.starting(&root, &f) { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
        hub.stop_root(None);
        // a server that fails to start: said, and not tried again on every request
        let bad = Arc::new(Hub::default()); *bad.test_bin.lock().unwrap() = Some(dir.join("no-such-server"));
        let (tx2, mut rx2) = futures::channel::mpsc::unbounded();
        assert!(bad.server(&root, &f, &tx2).is_none());
        let mut err = false;
        for _ in 0..300 { while let Ok(Some(e)) = rx2.try_next() { if let Event::Status(_, _, Status::Error(_)) = e { err = true; } } if err { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
        assert!(err, "the failure is said");
        assert!(bad.server(&root, &f, &tx2).is_none() && !bad.starting(&root, &f), "left alone for a while");
        let _ = std::fs::remove_dir_all(&dir);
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
        let srv = started(&hub, &root, &a, &tx).expect("started");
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
        let again = started(&hub, &root, &a, &tx).expect("started again");
        assert!(running(&mut rx));
        assert_eq!(fake::log(&bin).iter().filter(|m| m["m"] == "initialize").count(), 2);
        // a third crash in a few minutes: left alone, and said
        again.notify("test/crash", Value::Null); drop(again);
        for _ in 0..200 { if hub.servers.lock().unwrap().is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        let third = started(&hub, &root, &a, &tx).expect("third start"); assert!(running(&mut rx));
        third.notify("test/crash", Value::Null); drop(third);
        let mut said = false;
        for _ in 0..300 { while let Ok(Some(e)) = rx.try_next() { if let Event::Status(_, _, Status::Error(m)) = e { said = m.contains("stopped by itself"); } } if said { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert!(said, "keeps crashing: said in the status bar");
        assert!(hub.server(&root, &a, &tx).is_none(), "not started a fourth time at once");
        hub.stop_root(None);
        let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// 0.8.4: a Laravel project's PHP files get Laravel LSP too (when `artisan` is there), as a server of its own
    /// beside PHP's; a group turned off in Settings is never started (its status says Off).
    #[test]
    fn laravel_gets_its_own_helper_and_off_means_off() {
        let bin = fake::server("laravel");
        let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().to_string(); let a = format!("{root}/app.php");
        std::fs::write(&a, "<?php\n").unwrap();
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone());
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        assert!(hub.extras(&root, &a, &tx).is_empty(), "no artisan: PHP's only");
        std::fs::write(dir.join("artisan"), "").unwrap();
        let mut got = vec![];
        for _ in 0..300 { got = hub.extras(&root, &a, &tx); if !got.is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
        assert_eq!(got.iter().map(|s| s.group).collect::<Vec<_>>(), vec!["laravel"]);
        assert!(started(&hub, &root, &a, &tx).is_some_and(|s| s.group == "php"), "and PHP's own");
        assert_eq!(hub.running(&root).len(), 2);
        hub.stop_root(None);
        // off in Settings: not started, said
        hub.off_groups.lock().unwrap().insert("php".into());
        assert!(hub.server(&root, &a, &tx).is_none());
        assert_eq!(hub.status.lock().unwrap().get(&format!("{root}::php")).map(|x| x.1.clone()), Some(Status::Off));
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
        let srv = tests::started(&hub, &r, &path, &tx).expect("started");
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
