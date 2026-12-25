//! (0.18.2) What a language engine tells about itself, kept for the window: how far it is with reading the project, its
//! messages and errors, what it can do, and the questions it asks the editor (each gets a true answer).
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Condvar, Mutex, Weak};
use std::time::{Duration, Instant};
use super::lsp::{Event, Hub, Server};

// ---------------------------------------------------------------------------------------------------- reading
/// How far an engine is with the project. While it is not `Ready`, "nothing found" may only mean "not read yet".
#[derive(Clone, Debug, PartialEq)]
pub enum Reading { Starting, Project { what: String, percent: Option<u32> }, Ready }
impl Reading {
    /// "Reading project… 38 %" (None: ready).
    pub fn words(&self) -> Option<String> { match self { Reading::Ready => None, Reading::Starting => Some("Starting…".into()), Reading::Project { percent: Some(p), .. } => Some(format!("Reading project… {p} %")), _ => Some("Reading project…".into()) } }
}
/// The engines that say when they read the project: until they said it is done, they are not taken for ready.
fn tells(group: &str, label: &str) -> bool { matches!(group, "php" | "go" | "rs" | "java" | "kt") || label == "Pyrefly" }
/// Pyrefly says it only in what it writes as errors, and answers meanwhile with the files it has so far (a rename of 740 places gave 7):
/// whether this line begins (true) or ends its reading.
pub fn reads_line(line: &str) -> Option<bool> { if line.contains(" Populating up to ") { Some(true) } else if line.contains(" Populated all files in the workspace") { Some(false) } else { None } }
/// An engine that tells, and says nothing this long after its start, is taken for ready.
#[cfg(not(test))] const SILENT: Duration = Duration::from_secs(10);
#[cfg(test)] const SILENT: Duration = Duration::from_millis(300);
/// A reading that says nothing for this long is taken for over (its end was lost).
const LOST: Duration = Duration::from_secs(900);
struct Token { what: String, percent: Option<u32>, begun: bool, at: Instant }
#[derive(Default)]
pub struct Progress { on: HashMap<String, Token>, waits: Option<Instant>, once: bool, said_at: Option<Instant>, last: Option<Reading> }
/// Whether a progress is the project being read (not a check, a test run, a command; gopls keeps "Error loading workspace" up as long as
/// the error is there).
fn reads_project(token: &str, title: &str) -> bool {
    let t = format!("{token} {title}").to_lowercase();
    !["flycheck", "to analyze", "test", "diagnos", "error"].iter().any(|w| t.contains(w)) && ["index", "load", "scan", "workspace", "import", "initializ", "fetch", "build", "read", "roots", "sync", "resolv", "crategraph", "cacheprim", "metadata"].iter().any(|w| t.contains(w))
}
impl Progress {
    /// It answered `initialize`.
    pub fn started(&mut self, group: &str, label: &str) { if tells(group, label) && !self.once { self.waits = Some(Instant::now()); } }
    /// A progress was announced: before the first reading ended, that is what it will be.
    pub fn announced(&mut self, token: &Value) { if !self.once && self.on.len() < 64 { self.on.insert(token.to_string(), Token { what: String::new(), percent: None, begun: false, at: Instant::now() }); } }
    /// `$/progress`.
    pub fn told(&mut self, token: &Value, v: &Value) {
        let key = token.to_string(); let msg = v["message"].as_str().unwrap_or("").chars().take(200).collect::<String>(); let pct = v["percentage"].as_f64().map(|p| p.clamp(0., 100.) as u32);
        match v["kind"].as_str() {
            Some("begin") => {
                let title = v["title"].as_str().unwrap_or("");
                self.on.remove(&key);
                if reads_project(&key, title) && self.on.len() < 64 { self.on.insert(key, Token { what: if msg.is_empty() { title.chars().take(200).collect() } else { msg }, percent: pct, begun: true, at: Instant::now() }); }
            }
            Some("report") => { if let Some(t) = self.on.get_mut(&key).filter(|t| t.begun) { if !msg.is_empty() { t.what = msg; } if pct.is_some() { t.percent = pct; } t.at = Instant::now(); } }
            _ => { if self.on.remove(&key).is_some_and(|t| t.begun) && !self.on.values().any(|t| t.begun) { self.once = true; self.waits = None; } }
        }
    }
    /// An engine with words of its own for it (Intelephense, rust-analyzer, Eclipse JDT LS, Pyrefly).
    pub fn own(&mut self, name: &str, reading: bool) { self.told(&json!(name), &if reading { json!({"kind": "begin", "title": "Indexing"}) } else { json!({"kind": "end"}) }); if !reading { self.once = true; self.waits = None; } }
    pub fn state(&mut self) -> Reading {
        let once = self.once; self.on.retain(|_, t| if t.begun { t.at.elapsed() < LOST } else { !once && t.at.elapsed() < SILENT });
        if let Some(t) = self.on.values().filter(|t| t.begun).max_by_key(|t| t.at) { return Reading::Project { what: t.what.clone(), percent: t.percent } }
        if !self.on.is_empty() || self.waits.is_some_and(|t| t.elapsed() < SILENT) { return Reading::Project { what: String::new(), percent: None } }
        Reading::Ready
    }
    /// Whether the window should hear about it: another state at once, a new percentage twice a second.
    pub fn news(&mut self) -> bool {
        let now = self.state(); if self.last.as_ref() == Some(&now) { return false }
        let same_kind = matches!((&self.last, &now), (Some(Reading::Project { .. }), Reading::Project { .. }));
        if same_kind && self.said_at.is_some_and(|t| t.elapsed() < Duration::from_millis(500)) { return false }
        self.last = Some(now); self.said_at = Some(Instant::now()); true
    }
}

// ---------------------------------------------------------------------------------------------------- questions
/// The answer an engine waits for (`workspace/applyEdit`, `window/showDocument`, a message with choices). Dropped without one,
/// the engine hears `none`: it is never left waiting, and never told that something was done that was not.
pub struct Reply { srv: Weak<Server>, id: Value, none: Option<Value> }
impl Reply {
    pub fn new(srv: Weak<Server>, id: Value, none: Value) -> Self { Self { srv, id, none: Some(none) } }
    fn out(&mut self, v: Value) { self.none = None; if let Some(s) = self.srv.upgrade() { s.send(json!({"jsonrpc": "2.0", "id": self.id, "result": v})); } }
    pub fn send(mut self, v: Value) { self.out(v); }
    /// What became of a workspace edit (None: all of it was done).
    pub fn applied(self, failed: Option<&str>) { self.send(match failed { None => json!({"applied": true}), Some(why) => json!({"applied": false, "failureReason": why}) }) }
}
impl Drop for Reply { fn drop(&mut self) { if let Some(v) = self.none.take() { self.out(v); } } }

/// What an engine said: `window/showMessage` (level 1 error, 2 warning, 3 information), its log and its error output (4).
#[derive(Clone, Debug, PartialEq)]
pub struct Said { pub id: u64, pub key: String, pub label: String, pub level: u8, pub text: String, pub at: i64, /** the choices it offers (`Hub::answer`) */ pub choices: Vec<String> }
/// The newest are kept, in all and of one engine.
const SAID: usize = 400;
#[derive(Default)]
pub struct Messages { list: VecDeque<Said>, asks: HashMap<u64, Reply>, next: u64 }
impl Messages {
    pub fn add(&mut self, key: &str, label: &str, level: u8, text: &str, choices: Vec<String>, reply: Option<Reply>) -> (u64, Option<Reply>) {
        let text: String = text.trim().chars().take(2000).collect();
        // the same words again (a warning at every file): once, at its newest time
        if choices.is_empty() { if let Some(i) = self.list.iter().rposition(|m| m.key == key && m.text == text && m.level == level) { self.list.remove(i); } }
        self.next += 1; let id = self.next; let mut old = None;
        self.list.push_back(Said { id, key: key.into(), label: label.into(), level, text, at: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0), choices });
        if let Some(r) = reply { self.asks.insert(id, r); }
        if self.list.len() > SAID { let gone = self.list.iter().position(|m| m.level == 4).unwrap_or(0); if let Some(m) = self.list.remove(gone) { old = self.asks.remove(&m.id); } }
        (id, old)
    }
}
impl Hub {
    /// Kept for the window, which hears of it (its log only when it looks). A reply that falls out of the list is sent outside the lock.
    pub(super) fn heard(&self, key: &str, label: &str, level: u8, text: &str, choices: Vec<String>, reply: Option<Reply>, tx: &futures::channel::mpsc::UnboundedSender<Event>) {
        if text.trim().is_empty() { return }
        let (id, old) = self.messages.lock().unwrap().add(key, label, level, text, choices, reply); drop(old);
        if level < 4 { let _ = tx.unbounded_send(Event::Said(id)); }
    }
    /// One message.
    pub fn message(&self, id: u64) -> Option<Said> { self.messages.lock().unwrap().list.iter().find(|m| m.id == id).cloned() }
    /// What a project's engines said, the newest last (`level`: up to this one; 4: their logs too).
    pub fn said(&self, root: &str, level: u8) -> Vec<Said> { let pre = format!("{root}::"); self.messages.lock().unwrap().list.iter().filter(|m| m.level <= level && m.key.starts_with(&pre)).cloned().collect() }
    /// The person's choice for a message that offers some (None: closed without one).
    pub fn answer(&self, id: u64, choice: Option<&str>) { let r = self.messages.lock().unwrap().asks.remove(&id); if let Some(r) = r { r.send(choice.map_or(Value::Null, |c| json!({"title": c}))); } }
}

// ---------------------------------------------------------------------------------------------------- problems asked for
/// Problems of the engines that are asked for them (`textDocument/diagnostic`: ty, PHPantom, Kotlin LSP) instead of sending them.
#[derive(Default)]
pub struct Pull { q: Mutex<PullQ>, more: Condvar }
#[derive(Default)]
struct PullQ { due: HashSet<String>, closed: HashSet<String>, ended: bool, on: bool }
/// Typing pauses this long before the problems are asked for.
const PAUSE: Duration = Duration::from_millis(250);
impl Pull {
    /// This file's problems are to be asked for (again).
    pub fn due(&self, uri: &str) { let mut q = self.q.lock().unwrap(); if q.on && !q.ended { q.closed.remove(uri); q.due.insert(uri.to_string()); self.more.notify_one(); } }
    pub fn closed(&self, uri: &str) { let mut q = self.q.lock().unwrap(); if q.on && !q.ended { q.due.remove(uri); q.closed.insert(uri.to_string()); self.more.notify_one(); } }
    pub fn end(&self) { self.q.lock().unwrap().ended = true; self.more.notify_one(); }
    /// Ask from now on, `open`: the files open now.
    pub fn start(self: &Arc<Self>, srv: Weak<Server>, hub: Weak<Hub>, key: String, tx: futures::channel::mpsc::UnboundedSender<Event>, open: Vec<String>) {
        { let mut q = self.q.lock().unwrap(); if q.on || q.ended { return } q.on = true; q.due.extend(open); }
        let me = self.clone();
        std::thread::spawn(move || {
            let mut last: HashMap<String, Value> = HashMap::new(); let mut tries: HashMap<String, u8> = HashMap::new();
            loop {
                let (due, closed) = {
                    let mut q = me.q.lock().unwrap();
                    while q.due.is_empty() && q.closed.is_empty() && !q.ended { q = me.more.wait(q).unwrap(); }
                    // (a pause in the typing, never put off for more than a second)
                    let t0 = Instant::now();
                    while !q.ended && t0.elapsed() < Duration::from_secs(1) { let n = q.due.len(); let (g, r) = me.more.wait_timeout(q, PAUSE).unwrap(); q = g; if r.timed_out() && q.due.len() == n { break } }
                    if q.ended { return }
                    (std::mem::take(&mut q.due), std::mem::take(&mut q.closed))
                };
                for u in closed { last.remove(&u); tries.remove(&u); if let Some(h) = hub.upgrade() { h.set_diags(&super::lsp::path_of(&u), &key, vec![]); let _ = tx.unbounded_send(Event::Diagnostics(u, vec![])); } }
                let asked: Vec<_> = { let Some(s) = srv.upgrade() else { return }; let id = s.caps.lock().unwrap()["diagnosticProvider"]["identifier"].clone();
                    due.into_iter().filter_map(|u| { let v = s.version_of_uri(&u)?; let mut p = json!({"textDocument": {"uri": u}}); if !id.is_null() { p["identifier"] = id.clone(); } if let Some(r) = last.get(&u) { p["previousResultId"] = r.clone(); } let a = s.request("textDocument/diagnostic", p); Some((u, v, a)) }).collect() };
                for (u, v, a) in asked {
                    match futures::executor::block_on(a) {
                        Err(_) => {}
                        // (it was changing its mind: asked again a few times)
                        Ok(Err(_)) => { let n = tries.entry(u.clone()).or_insert(0); if *n < 3 { *n += 1; std::thread::sleep(PAUSE); me.due(&u); } }
                        Ok(Ok(r)) => {
                            tries.remove(&u);
                            let Some(s) = srv.upgrade() else { return };
                            // made for an older text: not used, the newer one's come (asked for by that edit)
                            if s.version_of_uri(&u) != Some(v) { continue }
                            drop(s); let Some(h) = hub.upgrade() else { return };
                            let mut put = |u: &str, r: &Value| { if r["kind"] != "full" { return } if r["resultId"].is_string() { last.insert(u.to_string(), r["resultId"].clone()); } else { last.remove(u); }
                                let d: Vec<lsp_types::Diagnostic> = r["items"].as_array().into_iter().flatten().filter_map(|x| serde_json::from_value(x.clone()).ok()).collect(); h.set_diags(&super::lsp::path_of(u), &key, d.clone()); let _ = tx.unbounded_send(Event::Diagnostics(u.to_string(), d)); };
                            put(&u, &r); for (o, x) in r["relatedDocuments"].as_object().into_iter().flatten() { put(o, x); }
                        }
                    }
                }
            }
        });
    }
}

// ---------------------------------------------------------------------------------------------------- what Tern can do
/// What Tern tells an engine it can do: only what it does. `list`: the window draws suggestions with snippets, both ranges, label
/// details and what comes later (`completionItem/resolve`), and semantic colours.
pub fn capabilities(list: bool) -> Value {
    let mut c = json!({
        "textDocument": {
            "synchronization": {"didSave": true, "dynamicRegistration": false},
            "completion": {"completionItem": {"snippetSupport": list, "documentationFormat": ["markdown", "plaintext"], "insertReplaceSupport": list, "labelDetailsSupport": list}, "contextSupport": true},
            "hover": {"contentFormat": ["markdown", "plaintext"]},
            "signatureHelp": {"signatureInformation": {"documentationFormat": ["markdown", "plaintext"], "parameterInformation": {"labelOffsetSupport": true}, "activeParameterSupport": true}, "contextSupport": true},
            "definition": {"linkSupport": true}, "declaration": {"linkSupport": true}, "typeDefinition": {"linkSupport": true}, "implementation": {"linkSupport": true}, "references": {},
            "documentHighlight": {}, "rename": {"prepareSupport": true}, "formatting": {"dynamicRegistration": false},
            // (0.9.1) Call Hierarchy and inlay hints (type and parameter names drawn in the text)
            "callHierarchy": {"dynamicRegistration": false}, "typeHierarchy": {"dynamicRegistration": false}, "inlayHint": {"dynamicRegistration": false},
            "codeAction": {"codeActionLiteralSupport": {"codeActionKind": {"valueSet": ["", "quickfix", "refactor", "refactor.extract", "refactor.inline", "refactor.rewrite", "refactor.move", "source", "source.generate", "source.organizeImports", "source.fixAll"]}}, "resolveSupport": {"properties": ["edit"]}, "dataSupport": true, "isPreferredSupport": true},
            "publishDiagnostics": {"relatedInformation": false, "versionSupport": true}, "diagnostic": {"dynamicRegistration": true, "relatedDocumentSupport": true},
        },
        // Tern tells the server about files changed on disk (Claude, git, a terminal): see lsp_files::watch_for_server
        "workspace": {"workspaceFolders": true, "configuration": true, "applyEdit": true, "symbol": {}, "executeCommand": {},
            "workspaceEdit": {"documentChanges": true, "resourceOperations": ["create", "rename", "delete"], "failureHandling": "undo"},
            "didChangeWatchedFiles": {"dynamicRegistration": true}, "fileOperations": {"dynamicRegistration": true, "willRename": true, "didRename": true}, "diagnostics": {"refreshSupport": true}, "inlayHint": {"refreshSupport": true}},
        "window": {"workDoneProgress": true, "showDocument": {"support": true}, "showMessage": {"messageActionItem": {"additionalPropertiesSupport": false}}},
        "general": {"positionEncodings": ["utf-16"]},
        "experimental": {"serverStatusNotification": true},
    });
    if list {
        c["textDocument"]["completion"]["completionItem"]["resolveSupport"] = json!({"properties": ["documentation", "detail", "additionalTextEdits"]});
        c["textDocument"]["semanticTokens"] = json!({"requests": {"range": true, "full": {"delta": false}}, "tokenTypes": ["namespace", "type", "class", "enum", "interface", "struct", "typeParameter", "parameter", "variable", "property", "enumMember", "event", "function", "method", "macro", "keyword", "modifier", "comment", "string", "number", "regexp", "operator", "decorator"], "tokenModifiers": ["declaration", "definition", "readonly", "static", "deprecated", "abstract", "async", "modification", "documentation", "defaultLibrary"], "formats": ["relative"], "overlappingTokenSupport": false, "multilineTokenSupport": false});
    }
    c
}
/// The place among the capabilities of something an engine registers later (`client/registerCapability`).
fn cap_of(method: &str) -> Option<&'static str> {
    Some(match method { "textDocument/diagnostic" => "diagnosticProvider", "textDocument/formatting" => "documentFormattingProvider", "textDocument/rename" => "renameProvider", "textDocument/completion" => "completionProvider", "textDocument/hover" => "hoverProvider", "textDocument/signatureHelp" => "signatureHelpProvider", "textDocument/definition" => "definitionProvider", "textDocument/implementation" => "implementationProvider", "textDocument/references" => "referencesProvider", "textDocument/codeAction" => "codeActionProvider", "textDocument/inlayHint" => "inlayHintProvider", "textDocument/semanticTokens" => "semanticTokensProvider", "textDocument/documentHighlight" => "documentHighlightProvider", "workspace/symbol" => "workspaceSymbolProvider", _ => return None })
}
pub fn registered(caps: &mut Value, params: &Value, on: bool) {
    if !caps.is_object() { *caps = json!({}); }
    // (the misspelled name is the protocol's own)
    for r in params[if on { "registrations" } else { "unregisterations" }].as_array().into_iter().flatten() {
        let m = r["method"].as_str().unwrap_or(""); let o = if r["registerOptions"].is_object() { r["registerOptions"].clone() } else { json!(true) };
        if let Some(c) = cap_of(m) { caps[c] = if on { o } else { Value::Null }; }
        else if let Some(op) = m.strip_prefix("workspace/").and_then(|m| m.strip_suffix("Files")) { if op.starts_with("will") || op == "didRename" { if !caps["workspace"].is_object() { caps["workspace"] = json!({}); } if !caps["workspace"]["fileOperations"].is_object() { caps["workspace"]["fileOperations"] = json!({}); } caps["workspace"]["fileOperations"][op] = if on { o } else { Value::Null }; } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The words the engines really send (recorded from PHPantom 1.1.0 and gopls 0.25): reading until their last reading ends,
    /// a check afterwards is no reading, one that starts again is.
    #[test]
    fn reading_is_what_the_engine_says() {
        let v = |k: &str, t: &str, p: u32| json!({"kind": k, "title": t, "percentage": p});
        let mut p = Progress::default(); p.started("php", "PHPantom"); assert!(matches!(p.state(), Reading::Project { .. }), "it tells, and said nothing yet");
        p.announced(&json!("phpantom/indexing/0")); p.told(&json!("phpantom/indexing/0"), &v("begin", "PHPantom: Indexing", 0)); assert!(p.news());
        p.told(&json!("phpantom/indexing/0"), &json!({"kind": "report", "message": "Scanning vendor packages (1470/8392 files)", "percentage": 38}));
        assert_eq!(p.state().words().as_deref(), Some("Reading project… 38 %")); assert!(!p.news(), "not at every report");
        p.told(&json!("phpantom/indexing/0"), &json!({"kind": "end"})); p.told(&json!("phpantom/full-index/1"), &v("begin", "PHPantom: Full index", 0)); assert_ne!(p.state(), Reading::Ready);
        p.told(&json!("phpantom/full-index/1"), &json!({"kind": "end"})); assert_eq!(p.state(), Reading::Ready); assert!(p.news());
        let mut g = Progress::default(); g.started("go", "gopls"); g.told(&json!("35"), &v("begin", "Setting up workspace", 0)); assert_ne!(g.state(), Reading::Ready); g.told(&json!("35"), &json!({"kind": "end"})); assert_eq!(g.state(), Reading::Ready);
        g.told(&json!("rustAnalyzer/flycheck/0"), &v("begin", "cargo check", 0)); assert_eq!(g.state(), Reading::Ready, "a check is no reading"); g.told(&json!("36"), &v("begin", "Setting up workspace", 0)); assert_ne!(g.state(), Reading::Ready, "it reads again");
        g.told(&json!("36"), &json!({"kind": "end"})); g.told(&json!("37"), &v("begin", "Error loading workspace", 0)); assert_eq!(g.state(), Reading::Ready, "an error that stays is no reading");
        // Pyrefly 1.5.3 says it in its log, its two steps in any order: only the second brings every file
        let mut y = Progress::default(); y.started("py", "Pyrefly"); assert_ne!(y.state(), Reading::Ready); let mut line = |l: &str| { if let Some(on) = reads_line(l) { y.own("own", on); } y.state() == Reading::Ready };
        for (l, ready) in [(" INFO Populating all files in the config (PythonToolMarker(\"/p/pyproject.toml\")).", false), (" INFO Populated all files in the project path, prepare to recheck open files.", false), (" INFO Populating up to 50000 files in the workspace (\"/p\").", false), (" INFO Validated open files and committed transaction.", false), (" INFO Populated all files in the workspace, prepare to recheck open files.", true), (" INFO Populating all files in the config (PythonToolMarker(\"/p/b/pyproject.toml\")).", true)] { assert_eq!(line(l), ready, "{l}"); }
        // (another engine for Python tells nothing)
        let mut b = Progress::default(); b.started("py", "basedpyright"); assert_eq!(b.state(), Reading::Ready);
        // one that never tells is ready when it runs
        let mut t = Progress::default(); t.started("ty", "ty"); assert_eq!(t.state(), Reading::Ready);
    }
    #[test]
    fn what_is_registered_later_counts() {
        let mut c = json!({"hoverProvider": true});
        registered(&mut c, &json!({"registrations": [{"id": "1", "method": "textDocument/diagnostic", "registerOptions": {"identifier": "ty"}}, {"id": "2", "method": "workspace/didChangeWatchedFiles"}, {"id": "3", "method": "workspace/willRenameFiles", "registerOptions": {"filters": []}}]}), true);
        assert_eq!((c["diagnosticProvider"]["identifier"].as_str(), c["workspace"]["fileOperations"]["willRename"].is_object()), (Some("ty"), true));
        registered(&mut c, &json!({"unregisterations": [{"id": "1", "method": "textDocument/diagnostic"}]}), false); assert!(c["diagnosticProvider"].is_null() && c["hoverProvider"] == true);
    }
}
