//! Language servers, like today's Tern (extras.rs server_for/lsp_install + lsp.ts): Intelephense, the TypeScript
//! server, Pyright and rust-analyzer, found in ~/.tern/servers, the project's node_modules or PATH. One server per
//! project and language group; it gets the open files and answers completion, hover, go-to-definition; its
//! diagnostics are shown in the editor.
use futures::channel::{mpsc::UnboundedSender, oneshot};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex};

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
    let full = crate::backend::extras::full_path();
    let mut cands = vec![servers_dir().join("node_modules/.bin").join(bin), Path::new(root).join("node_modules/.bin").join(bin)];
    if lang == "rs" { if let Ok(o) = Command::new("rustup").arg("which").arg("rust-analyzer").env("PATH", &full).output() { let p = String::from_utf8_lossy(&o.stdout).trim().to_string(); if !p.is_empty() { cands.push(PathBuf::from(p)); } } }
    for dir in full.split(':') { cands.push(Path::new(dir).join(bin)); }
    cands.into_iter().find(|c| c.is_file()).map(|c| (c, args.iter().map(|s| s.to_string()).collect())).ok_or_else(|| format!("not-installed:{hint}"))
}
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
pub fn uri_of(path: &str) -> String { format!("file://{}", path.split('/').map(|s| s.replace('%', "%25").replace(' ', "%20")).collect::<Vec<_>>().join("/")) }
pub fn path_of(uri: &str) -> String { uri.trim_start_matches("file://").replace("%20", " ").replace("%25", "%") }

#[derive(Clone, PartialEq, Debug)]
pub enum Status { Starting, Running, Missing(String), Error(String), Stopped }

pub enum Event { Diagnostics(String, Vec<lsp_types::Diagnostic>), Status(String, String, Status) } // (uri, ...) / (key, label, status)

pub struct Server {
    stdin: Mutex<ChildStdin>,
    child: Mutex<Child>,
    next: AtomicI64,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>,
    /// what the server was last told about each open file: (version, text hash)
    docs: Mutex<HashMap<String, (i32, u64)>>,
    pub label: &'static str,
}
fn frame(msg: &Value) -> Vec<u8> { let b = msg.to_string(); format!("Content-Length: {}\r\n\r\n{b}", b.len()).into_bytes() }
fn hash(t: &str) -> u64 { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); t.hash(&mut h); h.finish() }

impl Server {
    fn send(&self, msg: Value) { let mut s = self.stdin.lock().unwrap(); let _ = s.write_all(&frame(&msg)); let _ = s.flush(); }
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
    pub fn close(&self, path: &str) { let uri = uri_of(path); if self.docs.lock().unwrap().remove(&uri).is_some() { self.notify("textDocument/didClose", json!({"textDocument": {"uri": uri}})); } }
    pub fn saved(&self, path: &str) { let uri = uri_of(path); if self.docs.lock().unwrap().contains_key(&uri) { self.notify("textDocument/didSave", json!({"textDocument": {"uri": uri}})); } }
    pub fn stop(&self) { let _ = self.request("shutdown", Value::Null); self.notify("exit", Value::Null); let _ = self.child.lock().unwrap().kill(); }
}

#[derive(Default)]
pub struct Hub { pub servers: Mutex<HashMap<String, Arc<Server>>>, pub status: Mutex<HashMap<String, (String, Status)>>, pub off: std::sync::atomic::AtomicBool }

impl Hub {
    /// The server for a file (started on first use), or None when the language has none or it is not installed.
    pub fn server(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Option<Arc<Server>> {
        let info = lang_info(path)?;
        if self.off.load(Ordering::Relaxed) { return None } // UI tests: no outside processes
        let key = format!("{root}::{}", info.group);
        if let Some(s) = self.servers.lock().unwrap().get(&key) { return Some(s.clone()) }
        if let Some((_, st)) = self.status.lock().unwrap().get(&key) { if matches!(st, Status::Missing(_) | Status::Error(_)) { return None } }
        let set = |st: Status| { self.status.lock().unwrap().insert(key.clone(), (info.label.to_string(), st.clone())); let _ = tx.unbounded_send(Event::Status(key.clone(), info.label.to_string(), st)); };
        let (bin, args) = match server_for(info.lang, root) { Ok(x) => x, Err(e) => { set(Status::Missing(e.trim_start_matches("not-installed:").to_string())); return None } };
        set(Status::Starting);
        let mut child = match Command::new(&bin).args(&args).current_dir(root).env("PATH", crate::backend::extras::full_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn() { Ok(c) => c, Err(e) => { set(Status::Error(e.to_string())); return None } };
        let stdin = child.stdin.take()?; let stdout = child.stdout.take()?;
        let pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>> = Default::default();
        let srv = Arc::new(Server { stdin: Mutex::new(stdin), child: Mutex::new(child), next: AtomicI64::new(1), pending: pending.clone(), docs: Default::default(), label: info.label });
        // read the server's messages
        let (s2, tx2, key2, me) = (Arc::downgrade(&srv), tx.clone(), key.clone(), self.clone());
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop { let mut l = String::new(); if r.read_line(&mut l).unwrap_or(0) == 0 { let _ = tx2.unbounded_send(Event::Status(key2.clone(), String::new(), Status::Stopped)); me.servers.lock().unwrap().remove(&key2); return } let l = l.trim(); if l.is_empty() { break } if let Some(v) = l.strip_prefix("Content-Length:") { len = v.trim().parse().unwrap_or(0); } }
                let mut buf = vec![0u8; len]; if r.read_exact(&mut buf).is_err() { return }
                let Ok(m) = serde_json::from_slice::<Value>(&buf) else { continue };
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
        let root_uri = uri_of(root);
        let caps = json!({
            "textDocument": {
                "synchronization": {"didSave": true, "dynamicRegistration": false},
                "completion": {"completionItem": {"snippetSupport": false, "documentationFormat": ["markdown", "plaintext"], "insertReplaceSupport": false}, "contextSupport": true},
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "definition": {"linkSupport": true},
                "publishDiagnostics": {"relatedInformation": false},
            },
            "workspace": {"workspaceFolders": true, "configuration": true},
            "window": {"workDoneProgress": false, "showDocument": {"support": true}},
            "general": {"positionEncodings": ["utf-16"]},
        });
        let rx = srv.request("initialize", json!({"processId": std::process::id(), "rootUri": root_uri, "rootPath": root, "workspaceFolders": [{"uri": root_uri, "name": root.rsplit('/').next().unwrap_or("")}], "capabilities": caps, "initializationOptions": init_options(info.lang, root)}));
        let (s3, tx3, key3, label) = (srv.clone(), tx.clone(), key.clone(), info.label.to_string());
        std::thread::spawn(move || {
            match futures::executor::block_on(rx) {
                Ok(Ok(_)) => { s3.notify("initialized", json!({})); let _ = tx3.unbounded_send(Event::Status(key3, label, Status::Running)); }
                Ok(Err(e)) => { let _ = tx3.unbounded_send(Event::Status(key3, label, Status::Error(e))); }
                Err(_) => {}
            }
        });
        self.servers.lock().unwrap().insert(key, srv.clone());
        Some(srv)
    }
    /// Stop a project's servers (when it closes or sleeps), or all.
    pub fn stop_root(&self, root: Option<&str>) {
        let mut m = self.servers.lock().unwrap();
        let keys: Vec<String> = m.keys().filter(|k| root.is_none_or(|r| k.starts_with(&format!("{r}::")))).cloned().collect();
        for k in keys { if let Some(s) = m.remove(&k) { s.stop(); } }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn uris_round_trip() {
        let p = "/Users/me/My Project/a%b.ts";
        assert_eq!(super::path_of(&super::uri_of(p)), p);
        assert_eq!(super::uri_of("/a/b.ts"), "file:///a/b.ts");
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
