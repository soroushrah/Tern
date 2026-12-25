//! Language servers, like today's Tern (extras.rs server_for/lsp_install + lsp.ts): Intelephense, the TypeScript
//! server, Pyright and rust-analyzer, found in ~/.tern/servers, the project's node_modules or PATH. One server per
//! project and language group; it gets the open files and answers completion, hover, go-to-definition; its
//! diagnostics are shown in the editor.
use futures::channel::{mpsc::UnboundedSender, oneshot};
use ropey::Rope;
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
    // (0.18.2) named as the engine that is used there, where a language has several
    let r = super::lsp_recipes::used_at(path, group).and_then(super::lsp_recipes::recipe_id).or_else(|| super::lsp_recipes::recipe(group))?;
    Some(Lang { lang: group, lang_id, group, label: r.label })
}
/// A server of another group a file is also given (Laravel LSP for PHP files in a Laravel project).
pub fn extra_info(root: &str, path: &str) -> Vec<Lang> {
    let Some(base) = lang_info(path) else { return vec![] };
    super::lsp_recipes::extra_groups(root, path).into_iter().filter_map(|g| super::lsp_recipes::recipe(g).map(|r| Lang { lang: g, lang_id: base.lang_id, group: g, label: r.label })).collect()
}
/// The groups whose servers run (Settings → Languages & Tools): every recipe's.
pub fn groups() -> impl Iterator<Item = &'static str> { super::lsp_recipes::groups() }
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
pub enum Event { Diagnostics(String, Vec<lsp_types::Diagnostic>), Status(String, String, Status), ApplyEdit(Value, Reply),
    /// (0.18.2) a page or a file a server asks to show (`window/showDocument`'s params)
    Show(Value, Reply),
    /// how far it is with the project (`Hub::reading`), or what it can do, changed
    Reading,
    /// it said something (`Hub::message`)
    Said(u64),
    /// its answers changed: inlay hints (`inlayHint`), colours (`semanticTokens`) are to be asked for again (key, which)
    Refresh(String, String) }
pub use super::lsp_state::{Reading, Reply};

/// (0.18.2) A text as an editor showed it at one moment. Made where the text is read (the window's thread): a server gets texts
/// from several threads, and an older one never takes the place of a newer one.
#[derive(Clone)]
pub struct Text { s: Arc<Late>, n: u64 }
/// The editor's own pieces of text, which cost nothing to keep; whoever reads it as one string, off the window's thread, makes the copy.
struct Late { rope: Rope, s: std::sync::OnceLock<String> }
static MOMENT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
fn moment() -> u64 { MOMENT.fetch_add(1, Ordering::Relaxed) }
impl Text {
    pub fn of(rope: &Rope) -> Self { Self { s: Arc::new(Late { rope: rope.clone(), s: Default::default() }), n: moment() } }
    pub fn new(s: String) -> Self { Self::of(&Rope::from_str(&s)) }
}
impl std::ops::Deref for Text { type Target = str; fn deref(&self) -> &str { self.s.s.get_or_init(|| self.s.rope.to_string()) } }
/// What `sync` takes: a text of now, or one of a moment (`Text`).
pub enum Src<'a> { Str(&'a str), Rope(&'a Rope) }
impl Src<'_> {
    fn is(&self, t: &Rope) -> bool { match self { Src::Str(s) => t.len() == s.len() && *t == **s, Src::Rope(r) => rope_change(t, r).is_none() } }
    fn rope(&self) -> Rope { match self { Src::Str(s) => Rope::from_str(s), Src::Rope(r) => (*r).clone() } }
}
pub trait Told { fn told(&self) -> (Src<'_>, u64); }
impl Told for str { fn told(&self) -> (Src<'_>, u64) { (Src::Str(self), moment()) } }
impl Told for String { fn told(&self) -> (Src<'_>, u64) { (Src::Str(self), moment()) } }
impl Told for Text { fn told(&self) -> (Src<'_>, u64) { (Src::Rope(&self.s.rope), self.n) } }

/// (0.18.2) An answer on its way. Dropped before it came (the next key, a closed box), the server is told that nobody waits
/// (`$/cancelRequest`), or never asked when the question had not gone out yet.
pub struct Answer { rx: oneshot::Receiver<Result<Value, String>>, srv: std::sync::Weak<Server>, id: Arc<AtomicI64> }
impl Answer {
    /// The answer if it is there (None: not yet).
    pub fn try_recv(&mut self) -> Result<Option<Result<Value, String>>, oneshot::Canceled> { self.rx.try_recv() }
    /// The answer, waited for until `end` (not for the window's thread). None: none by then, or an error.
    fn within(mut self, end: std::time::Instant) -> Option<Value> { loop { match self.try_recv() { Ok(None) if std::time::Instant::now() < end => std::thread::sleep(std::time::Duration::from_millis(5)), Ok(Some(Ok(v))) => return Some(v), _ => return None } } }
}
impl std::future::Future for Answer {
    type Output = Result<Result<Value, String>, oneshot::Canceled>;
    fn poll(mut self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<Self::Output> { std::pin::Pin::new(&mut self.rx).poll(cx) }
}
impl Drop for Answer { fn drop(&mut self) { if let Some(s) = self.srv.upgrade() { s.cancel(self.id.load(Ordering::Relaxed)); } } }

pub struct Server {
    /// what goes to it, in order: a thread of its own writes it (0.18.1). A server that does not read yet (starting, or
    /// busy with a big file) keeps that thread waiting, never the one that asks (the window's, while typing).
    out: Arc<Queue>,
    /// what waits for its answer to `initialize` (nothing may be sent before it); None: it answered. The files are not in
    /// it: each is opened then with its text of that moment, whatever was typed meanwhile (`begin`).
    held: Mutex<Option<Vec<Value>>>,
    child: Mutex<Option<Child>>,
    /// a server on another Mac: (its ID, the process id there)
    remote: Option<(String, String)>,
    next: AtomicI64,
    pending: Arc<Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>>,
    /// (0.18.2) the questions on their way, to ask one again that the server dropped (`answered`)
    again: Mutex<HashMap<i64, Again>>,
    /// what the server was last told about each open file (its version and text then): (0.9.1) an edit goes to it as
    /// the range that changed when it can take that (TextDocumentSyncKind.Incremental), the whole text otherwise
    docs: Mutex<HashMap<String, Doc>>,
    /// (0.9.1 review) how many sends to a server on another machine were lost when last looked (remote::proc_lost):
    /// a lost edit would leave its copy wrong for good, so every open file is sent whole again after one
    lost_seen: std::sync::atomic::AtomicU64,
    /// (0.9.1 review) per edit-making request (formatting, rename, code actions) in flight: the file and its version
    /// when it was sent; edits that come for an older text are refused or pinned to the version they were made for
    asked: Arc<Mutex<HashMap<i64, Asked>>>,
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
    /// itself (what is given out holds it only weakly)
    me: std::sync::Weak<Server>,
    /// (0.18.2) how far it is with reading the project; its folder; the problems it is asked for
    progress: Mutex<super::lsp_state::Progress>, folder: String, pull: Arc<super::lsp_state::Pull>,
}
/// What waits to be written to a server (0.18.1). It stays small whatever the server does: a whole text of a file takes the
/// place of an older one that nothing asked about, and a server that lets more than `most` pile up hangs: it is ended
/// (`hung`) and started again as after a crash, its open files given as they are then.
struct Queue { list: Mutex<Queued>, more: std::sync::Condvar, most: usize, hung: std::sync::OnceLock<Box<dyn Fn() + Send + Sync>> }
#[derive(Default)]
struct Queued { msgs: std::collections::VecDeque<(Value, usize)>, bytes: usize, ended: bool }
/// (a `didOpen` does not count: there is one per open file)
const QUEUE_MOST: usize = 32 << 20;
/// About how many bytes a message takes.
fn weight(v: &Value) -> usize { match v { Value::String(s) => s.len() + 24, Value::Array(a) => a.iter().map(weight).sum::<usize>() + 24, Value::Object(o) => o.iter().map(|(k, x)| k.len() + 24 + weight(x)).sum::<usize>() + 24, _ => 24 } }
/// The file whose whole text this `didChange` brings.
fn whole_text_of(m: &Value) -> Option<&str> {
    if m["method"] != "textDocument/didChange" { return None }
    let c = m["params"]["contentChanges"].as_array()?; if c.len() != 1 || c[0].get("range").is_some() { return None }
    m["params"]["textDocument"]["uri"].as_str()
}
impl Queue {
    fn new(most: usize) -> Arc<Self> { Arc::new(Self { list: Default::default(), more: Default::default(), most, hung: Default::default() }) }
    /// `asked`: whether someone still waits for a request's answer.
    fn put(&self, msg: Value, asked: impl Fn(i64) -> bool) {
        let mut q = self.list.lock().unwrap(); if q.ended { return }
        if let Some(uri) = whole_text_of(&msg) {
            // back to the last thing that needs the text of its moment: a request someone waits for, or this file saved,
            // closed or opened
            let mut i = q.msgs.len();
            while i > 0 {
                let m = &q.msgs[i - 1].0; let id = m["id"].as_i64().filter(|_| m.get("method").is_some());
                if id.is_some_and(&asked) { break }
                let here = m["params"]["textDocument"]["uri"].as_str() == Some(uri);
                if here && id.is_none() && m["method"] != "textDocument/didChange" { break }
                // (a request nobody waits for any more goes too)
                if here || id.is_some() { let gone = q.msgs.remove(i - 1); q.bytes -= gone.map_or(0, |g| g.1); }
                i -= 1;
            }
        }
        let n = if msg["method"] == "textDocument/didOpen" { 0 } else { weight(&msg) };
        q.msgs.push_back((msg, n)); q.bytes += n;
        if q.bytes > self.most { *q = Queued { ended: true, ..Default::default() }; drop(q); if let Some(f) = self.hung.get() { f(); } }
        self.more.notify_one();
    }
    /// The next one, when there is one; None: the server is let go.
    fn next(&self) -> Option<Value> {
        let mut q = self.list.lock().unwrap();
        loop { if let Some((m, n)) = q.msgs.pop_front() { q.bytes -= n; return Some(m) } if q.ended { return None } q = self.more.wait(q).unwrap(); }
    }
    fn over(&self) -> bool { self.list.lock().unwrap().ended }
    /// A request that did not go out yet is taken back.
    fn take_back(&self, id: i64) -> bool {
        let mut q = self.list.lock().unwrap();
        let Some(i) = q.msgs.iter().position(|m| m.0["id"].as_i64() == Some(id) && m.0.get("method").is_some()) else { return false };
        if let Some((_, n)) = q.msgs.remove(i) { q.bytes -= n; } true
    }
    /// Nothing more comes (what is there is still written).
    fn end(&self) { self.list.lock().unwrap().ended = true; self.more.notify_one(); }
    /// Nothing can be written any more: nothing is kept.
    fn stop(&self) { *self.list.lock().unwrap() = Queued { ended: true, ..Default::default() }; self.more.notify_one(); }
}
impl Drop for Server { fn drop(&mut self) {
    self.out.end(); self.pull.end();
    // (its end is asked for: an ended program stays in the system's list until then)
    if let Some(mut c) = self.child.get_mut().unwrap_or_else(|e| e.into_inner()).take() { let _ = c.kill(); std::thread::spawn(move || { let _ = c.wait(); }); }
} }
/// Change every file URI (a whole string), wherever it is in a message: also a name in an object (a rename's `changes`).
fn map_uris(v: Value, f: &dyn Fn(&str) -> Option<String>) -> Value {
    match v {
        Value::String(s) => match f(&s) { Some(n) => Value::String(n), None => Value::String(s) },
        Value::Array(a) => Value::Array(a.into_iter().map(|x| map_uris(x, f)).collect()),
        Value::Object(o) => Value::Object(o.into_iter().map(|(k, x)| (f(&k).unwrap_or(k), map_uris(x, f))).collect()),
        x => x,
    }
}
/// What a server was told about one open file.
struct Doc { version: i32, /** shares its pieces with the editor's */ text: Rope, lang: String, /** the moment of its text (`Text`) */ n: u64,
    /// ranged edits sent since the whole text last went (to a server on another machine: the whole text again now
    /// and then, so a copy that went wrong somehow is put right)
    ranged: u32, full_at: std::time::Instant }
/// (0.9.1 review) To a server on another machine the whole text goes again after this many ranged edits or this long
/// (cheap insurance: whatever happened on the way, its copy is the editor's text again).
const FULL_EVERY: u32 = 200;
const FULL_AFTER: std::time::Duration = std::time::Duration::from_secs(120);
/// The requests whose answers are edits computed on the file's text (applied only to the text they were made for).
const EDIT_REQUESTS: &[&str] = &["textDocument/formatting", "textDocument/rangeFormatting", "textDocument/onTypeFormatting", "textDocument/rename", "textDocument/codeAction"];
/// What the editor says when a helper's edits came for an older text (never applied: they would corrupt the file).
pub const STALE_ASK: &str = "The file changed meanwhile";
pub const STALE_EDIT: &str = "The file changed while the language helper worked: nothing was changed, try again";
pub(crate) fn frame(msg: &Value) -> Vec<u8> { let b = msg.to_string(); format!("Content-Length: {}\r\n\r\n{b}", b.len()).into_bytes() }

/// (0.9.1) The one edit that turns `old` into `new`, as `didChange` sends it to a server that takes ranges: what the
/// two share at the start and at the end stays, the rest is replaced (a typed letter, a paste, a deleted line, a
/// reformat). Positions as servers count them (lines split at `\n`, `\r\n` or `\r`; columns in UTF-16 units); never
/// between `\r` and `\n`. None: the same text.
pub fn text_change(old: &str, new: &str) -> Option<Value> {
    let (p, e, text) = byte_change(old, new)?;
    let (a, b) = positions(old, p, e);
    Some(json!({"range": {"start": {"line": a.0, "character": a.1}, "end": {"line": b.0, "character": b.1}}, "text": text}))
}
/// The same edit as byte offsets of `old` (start, end) and the text put there (whole characters; never between `\r`
/// and `\n`). None: the same text.
pub fn byte_change<'a>(old: &str, new: &'a str) -> Option<(usize, usize, &'a str)> {
    if old == new { return None }
    let (ob, nb) = (old.as_bytes(), new.as_bytes());
    let mut p = ob.iter().zip(nb).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(p) || !new.is_char_boundary(p) { p -= 1; }
    if p > 0 && ob[p - 1] == b'\r' && ob.get(p) == Some(&b'\n') { p -= 1; }
    let room = (ob.len() - p).min(nb.len() - p);
    let mut k = ob.iter().rev().zip(nb.iter().rev()).take(room).take_while(|(a, b)| a == b).count();
    while !old.is_char_boundary(ob.len() - k) || !new.is_char_boundary(nb.len() - k) { k -= 1; }
    let e = ob.len() - k;
    if k > 0 && e > 0 && ob[e - 1] == b'\r' && ob[e] == b'\n' { k -= 1; }
    let e = ob.len() - k;
    Some((p, e, &new[p..nb.len() - k]))
}
/// (0.18.2) The same for two texts kept in pieces, as bytes (start and end in `old`, end in `new`). An edit leaves nearly all pieces as
/// they are, the very same ones in both: those are not read.
pub fn rope_change(old: &Rope, new: &Rope) -> Option<(usize, usize, usize)> {
    /// How many bytes two walks over pieces have alike, from their start (`back`: from their end).
    fn alike<'a>(mut a: impl FnMut() -> Option<&'a str>, mut b: impl FnMut() -> Option<&'a str>, back: bool, most: usize) -> usize {
        let (mut x, mut y): (&[u8], &[u8]) = (&[], &[]); let mut n = 0;
        while n < most {
            if x.is_empty() { match a() { Some(s) => { x = s.as_bytes(); continue } None => break } } if y.is_empty() { match b() { Some(s) => { y = s.as_bytes(); continue } None => break } }
            let k = x.len().min(y.len()); let (p, q) = if back { (&x[x.len() - k..], &y[y.len() - k..]) } else { (&x[..k], &y[..k]) };
            if !std::ptr::eq(p, q) && p != q { n += if back { p.iter().rev().zip(q.iter().rev()).take_while(|(a, b)| a == b).count() } else { p.iter().zip(q).take_while(|(a, b)| a == b).count() }; break }
            n += k; (x, y) = if back { (&x[..x.len() - k], &y[..y.len() - k]) } else { (&x[k..], &y[k..]) };
        }
        n.min(most)
    }
    if ropey::extra::esoterica::ropes_are_instances(old, new) { return None }
    let (o, n) = (old.len(), new.len()); let (mut a, mut b) = (old.chunks(), new.chunks());
    let mut p = alike(|| a.next(), || b.next(), false, o.min(n));
    if p == o && p == n { return None }
    while !old.is_char_boundary(p) || !new.is_char_boundary(p) { p -= 1; }
    let crlf = |i: usize| i > 0 && i < o && old.byte(i) == b'\n' && old.byte(i - 1) == b'\r';
    if crlf(p) { p -= 1; }
    let (mut a, mut b) = (old.chunks_at(o).0, new.chunks_at(n).0);
    let mut k = alike(|| a.prev(), || b.prev(), true, (o - p).min(n - p));
    while !old.is_char_boundary(o - k) || !new.is_char_boundary(n - k) { k -= 1; }
    if k > 0 && crlf(o - k) { k -= 1; }
    Some((p, o - k, n - k))
}
/// That edit as `didChange` sends it.
fn edit_of(old: &Rope, new: &Rope) -> Option<Value> {
    let (p, e, e2) = rope_change(old, new)?; let (a, b) = (place(old, p), place(old, e));
    Some(json!({"range": {"start": {"line": a.0, "character": a.1}, "end": {"line": b.0, "character": b.1}}, "text": new.slice(p..e2).to_string()}))
}
/// The (line, UTF-16 column) of a byte of a text, as servers count them.
fn place(t: &Rope, at: usize) -> (u32, u32) {
    let line = t.byte_to_line_idx(at, ropey::LineType::LF_CR); let start = t.line_to_byte_idx(line, ropey::LineType::LF_CR);
    (line as u32, (t.byte_to_utf16_idx(at) - t.byte_to_utf16_idx(start)) as u32)
}
/// The (line, UTF-16 column) of two byte offsets of a text (`a` ≤ `b`), in one pass.
fn positions(t: &str, a: usize, b: usize) -> ((u32, u32), (u32, u32)) {
    let (mut line, mut col) = (0u32, 0u32); let mut at_a = (0, 0);
    let mut it = t.char_indices().peekable();
    loop {
        let (i, c) = match it.peek() { Some(&(i, c)) => (i, Some(c)), None => (t.len(), None) };
        if i == a { at_a = (line, col); }
        if i == b { return (at_a, (line, col)) }
        let Some(c) = c else { return (at_a, (line, col)) };
        it.next();
        match c { '\n' => { line += 1; col = 0; } '\r' => { if it.peek().map(|x| x.1) != Some('\n') { line += 1; col = 0; } else { col += 1; } } c => col += c.len_utf16() as u32 }
    }
}

/// (0.9.1 review) An answer with edits, for the version of the file it was asked at (`v`; `now`: the file's version
/// when it came): formatting and rename made for an older text are refused; a rename's and code actions' edits of
/// that file are pinned to `v` (a `changes` entry becomes a versioned `documentChanges` one), so applying them later
/// checks the version (`Hub::edit_fits`).
pub fn answer_for_version(method: &str, r: &mut Value, uri: &str, v: i32, now: Option<i32>) -> Result<Value, String> {
    let moved = now != Some(v);
    match method {
        "textDocument/codeAction" => { if let Some(a) = r.as_array_mut() { for x in a.iter_mut() { if x.get("edit").is_some() { pin_version(&mut x["edit"], uri, v); } } } Ok(r.take()) }
        _ if moved => Err(STALE_EDIT.to_string()),
        "textDocument/rename" => { pin_version(r, uri, v); Ok(r.take()) }
        _ => Ok(r.take()),
    }
}
/// A workspace edit's edits of `uri` say they were made for version `v` (other files' edits: no version, as sent).
pub fn pin_version(edit: &mut Value, uri: &str, v: i32) {
    if !edit.is_object() { return }
    let mut dc = edit["documentChanges"].as_array().cloned().unwrap_or_default();
    for d in dc.iter_mut() { if d.get("edits").is_some() && d["textDocument"]["uri"] == uri && d["textDocument"]["version"].is_null() { d["textDocument"]["version"] = json!(v); } }
    if let Some(ch) = edit["changes"].as_object().cloned() {
        for (u, e) in ch { dc.push(json!({"textDocument": {"uri": u, "version": if u == uri { json!(v) } else { Value::Null }}, "edits": e})); }
        if let Some(o) = edit.as_object_mut() { o.remove("changes"); }
    }
    if !dc.is_empty() { edit["documentChanges"] = Value::Array(dc); }
}
/// The files a workspace edit changes and the version each names (None: no version).
pub fn edit_versions(edit: &Value) -> Vec<(String, Option<i64>)> {
    let mut out: Vec<(String, Option<i64>)> = vec![];
    for u in edit["changes"].as_object().into_iter().flat_map(|o| o.keys()) { out.push((path_of(u), None)); }
    for d in edit["documentChanges"].as_array().into_iter().flatten() { if d.get("edits").is_some() { if let Some(u) = d["textDocument"]["uri"].as_str() { out.push((path_of(u), d["textDocument"]["version"].as_i64())); } } }
    out
}

/// What an engine says that dropped a question again and again, because the project changes all the time.
pub const BUSY: &str = "The language helper is busy with changes: try again";
/// A file, its version and what was asked about it (see `answered`).
type Asked = (String, i32, &'static str);
/// A question to ask again: the message, its file's version, how often still, and its number (for who waits).
struct Again { msg: Value, v: Option<i32>, left: u8, id: Arc<AtomicI64> }
/// Who waits for an answer.
type Waiting = Mutex<HashMap<i64, oneshot::Sender<Result<Value, String>>>>;
// The locks of a server, in the order they are taken: `docs`, `held`, its queue, `pending`, `asked`. Never one while a later one
// is held: the window's thread (`sync`) and the one that reads the server would wait for each other for ever.
impl Server {
    /// Sent now (its turn in the queue), also before it answered `initialize`.
    pub(super) fn send(&self, msg: Value) { self.out.put(msg, |id| self.pending.lock().unwrap().get(&id).is_some_and(|w| !w.is_canceled())); }
    /// Sent when it takes messages: at once, or after its answer to `initialize`.
    fn say(&self, msg: Value) { if self.out.over() { return } let mut h = self.held.lock().unwrap(); match h.as_mut() {
        Some(v) => { if v.len() >= 256 { let p = self.pending.lock().unwrap(); v.retain(|m| m["id"].as_i64().is_none_or(|i| p.get(&i).is_some_and(|w| !w.is_canceled()))); } v.push(msg) }
        None => self.send(msg) } }
    /// Writes to a server what is sent to it, until the server is let go (its input closes then).
    fn writer(q: Arc<Queue>, mut stdin: Box<dyn Write + Send>, machine: Option<String>) {
        std::thread::spawn(move || {
            // to a server on another machine: its own paths
            let from = machine.map(|id| format!("file:///tern-remote/{id}/"));
            while let Some(msg) = q.next() {
                let msg = match &from { Some(f) => map_uris(msg, &|u| u.strip_prefix(f.as_str()).map(|r| format!("file:///{r}"))), None => msg };
                if stdin.write_all(&frame(&msg)).and_then(|_| stdin.flush()).is_err() { q.stop(); return }
            }
        });
    }
    /// It answered `initialize` (`ok`: it runs): it is told so, then every open file as it is now, then what waited.
    fn begin(&self, ok: bool) {
        let d = self.docs.lock().unwrap(); let mut h = self.held.lock().unwrap();
        let Some(waited) = h.take() else { return };
        let note = |method: &str, params: Value| self.send(json!({"jsonrpc": "2.0", "method": method, "params": params}));
        if ok {
            note("initialized", json!({}));
            if !self.settings.is_null() { note("workspace/didChangeConfiguration", json!({"settings": self.settings})); }
        }
        for (u, doc) in d.iter() { note("textDocument/didOpen", json!({"textDocument": {"uri": u, "languageId": doc.lang, "version": doc.version, "text": doc.text.to_string()}})); self.pull.due(u); }
        for m in waited { self.send(m); }
    }
    pub fn notify(&self, method: &str, params: Value) { self.say(json!({"jsonrpc": "2.0", "method": method, "params": params})); }
    pub fn request(&self, method: &str, params: Value) -> Answer {
        let v = self.version_in(&params); let (id, rx) = self.put(method, params, v); Answer { rx, srv: self.me.clone(), id }
    }
    fn version_in(&self, params: &Value) -> Option<i32> { params["textDocument"]["uri"].as_str().and_then(|u| self.docs.lock().unwrap().get(u).map(|d| d.version)) }
    /// Ask about a file as it was when `text` was read: the server is told that text first. A newer one is with it already: the
    /// answer would be for another text, nothing is asked.
    pub async fn ask(&self, path: &str, lang_id: &str, text: &Text, method: &str, params: Value) -> Result<Value, String> {
        if !self.sync(path, lang_id, text) { return Err(STALE_ASK.into()) }
        self.request(method, params).await.unwrap_or_else(|_| Err("The language helper stopped".into()))
    }
    /// Nobody waits for this answer any more.
    fn cancel(&self, id: i64) {
        let w = self.pending.lock().unwrap().remove(&id); if w.is_none() { return } drop(w); self.asked.lock().unwrap().remove(&id); self.again.lock().unwrap().remove(&id);
        let unsent = { let mut h = self.held.lock().unwrap(); h.as_mut().is_some_and(|v| { let n = v.len(); v.retain(|m| m["id"].as_i64() != Some(id)); v.len() != n }) };
        if !unsent && !self.out.take_back(id) { self.notify("$/cancelRequest", json!({"id": id})); }
    }
    fn put(&self, method: &str, params: Value, v: Option<i32>) -> (Arc<AtomicI64>, oneshot::Receiver<Result<Value, String>>) {
        let id = self.next.fetch_add(1, Ordering::Relaxed); let (tx, rx) = oneshot::channel(); let num = Arc::new(AtomicI64::new(id));
        if let (Some(m), Some(u)) = (EDIT_REQUESTS.iter().find(|m| **m == method), params["textDocument"]["uri"].as_str()) {
            if let Some(v) = v { self.asked.lock().unwrap().insert(id, (u.to_string(), v, m)); }
        }
        { let mut p = self.pending.lock().unwrap();
          // (0.18.1) a server that does not answer: the questions nobody waits for any more are forgotten
          if p.len() >= 256 { p.retain(|_, w| !w.is_canceled()); self.asked.lock().unwrap().retain(|i, _| *i == id || p.contains_key(i)); self.again.lock().unwrap().retain(|i, _| p.contains_key(i)); }
          p.insert(id, tx); }
        let m = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        // (a command may have done something already; diagnostics are asked for again where they are read)
        if !matches!(method, "initialize" | "shutdown" | "workspace/executeCommand" | "textDocument/diagnostic") { self.again.lock().unwrap().insert(id, Again { msg: m.clone(), v, left: 2, id: num.clone() }); }
        if method == "initialize" { self.send(m); } else { self.say(m); }
        // (0.18.1) it ended or was stopped: who asks hears it now (looked at after it waits: an end meanwhile clears it)
        if self.out.over() || self.stopping.load(Ordering::Relaxed) { self.forget(id); }
        (num, rx)
    }
    fn forget(&self, id: i64) { let w = self.pending.lock().unwrap().remove(&id); drop(w); self.asked.lock().unwrap().remove(&id); self.again.lock().unwrap().remove(&id); }
    /// (0.18.1) It ended: nothing waits for it any more, and what was to be sent goes.
    fn let_go(&self) {
        self.pull.end(); self.out.stop(); if let Some(v) = self.held.lock().unwrap().as_mut() { v.clear(); }
        self.nobody_waits();
    }
    fn nobody_waits(&self) { let w = std::mem::take(&mut *self.pending.lock().unwrap()); drop(w); self.asked.lock().unwrap().clear(); self.again.lock().unwrap().clear(); }
    /// Its answer to request `id`, for who waits. (0.9.1 review) Edits made for an older text than the editor's are never applied.
    fn answered(srv: &std::sync::Weak<Server>, pending: &Waiting, asked: &Mutex<HashMap<i64, Asked>>, id: i64, m: &Value) {
        let ctx = asked.lock().unwrap().remove(&id); let w = pending.lock().unwrap().remove(&id); let s = srv.upgrade(); let again = s.as_ref().and_then(|s| s.again.lock().unwrap().remove(&id)); let Some(w) = w else { return };
        // (dropped because something changed: cancelled, content modified, cancelled by the server. About the same text: asked again)
        let dropped = matches!(m["error"]["code"].as_i64(), Some(-32802..=-32800));
        if dropped && let (Some(s), Some(mut a)) = (&s, again) && !w.is_canceled() && !s.stopping.load(Ordering::Relaxed) && a.v == s.version_in(&a.msg["params"]) {
            if a.left == 0 { let _ = w.send(Err(BUSY.into())); return }
            let new = s.next.fetch_add(1, Ordering::Relaxed); a.left -= 1; a.msg["id"] = json!(new); a.id.store(new, Ordering::Relaxed); let msg = a.msg.clone();
            if let Some(c) = ctx { asked.lock().unwrap().insert(new, c); } pending.lock().unwrap().insert(new, w); s.again.lock().unwrap().insert(new, a); s.say(msg);
            if s.out.over() || s.stopping.load(Ordering::Relaxed) { s.forget(new); } return
        }
        let r = if m.get("error").is_some() { Err(m["error"]["message"].as_str().unwrap_or("error").to_string()) } else {
            let mut r = m["result"].clone();
            match ctx { Some((uri, v, method)) => { let now = s.and_then(|s| s.docs.lock().unwrap().get(&uri).map(|d| d.version)); answer_for_version(method, &mut r, &uri, v, now) } None => Ok(r) }
        };
        let _ = w.send(r);
    }
    /// Tell the server about a file's current text (open it the first time; on a change, the range that changed when
    /// it takes ranges, else the whole text). Sent in order: the documents' lock is held while it is put in the queue (two
    /// edits never reach it the other way round, which would leave its copy wrong). Before it answered `initialize` the
    /// text is only kept: `begin` opens the file with it. False: it has a newer text already, this one is not sent (`Text`).
    pub fn sync<T: Told + ?Sized>(&self, path: &str, lang_id: &str, text: &T) -> bool {
        let uri = uri_of(path); let (text, n) = text.told();
        let mut d = self.docs.lock().unwrap();
        if let Some(doc) = d.get_mut(&uri) { if text.is(&doc.text) { doc.n = doc.n.max(n); } else if doc.n > n { return false } else { doc.n = n; } }
        if self.held.lock().unwrap().is_some() {
            let now = std::time::Instant::now();
            match d.get_mut(&uri) {
                None => { d.insert(uri, Doc { version: 1, text: text.rope(), lang: lang_id.to_string(), n, ranged: 0, full_at: now }); }
                // (a new version: an answer asked for the older text is not taken for this one)
                Some(doc) if !text.is(&doc.text) => { doc.version += 1; doc.text = text.rope(); doc.full_at = now; }
                _ => {}
            }
            return true
        }
        // (0.9.1 review) a send to a server on another machine was lost (the connection dropped): its copies may be
        // wrong, so each open file is opened again with its whole text (a lost didOpen or didClose is put right too)
        if let Some((_, tid)) = &self.remote {
            let lost = super::remote::proc_lost(tid);
            if self.lost_seen.swap(lost, Ordering::Relaxed) != lost {
                for (u, doc) in d.iter_mut() {
                    doc.version += 1; doc.ranged = 0; doc.full_at = std::time::Instant::now();
                    self.notify("textDocument/didClose", json!({"textDocument": {"uri": u}}));
                    self.notify("textDocument/didOpen", json!({"textDocument": {"uri": u, "languageId": doc.lang, "version": doc.version, "text": doc.text.to_string()}}));
                }
            }
        }
        match d.get_mut(&uri) {
            None => {
                let text = text.rope(); let whole = text.to_string();
                d.insert(uri.clone(), Doc { version: 1, text, lang: lang_id.to_string(), n, ranged: 0, full_at: std::time::Instant::now() });
                self.notify("textDocument/didOpen", json!({"textDocument": {"uri": uri, "languageId": lang_id, "version": 1, "text": whole}})); self.pull.due(&uri);
            }
            Some(doc) if !text.is(&doc.text) => {
                let full_due = self.remote.is_some() && (doc.ranged >= FULL_EVERY || doc.full_at.elapsed() >= FULL_AFTER); let text = text.rope();
                // (only what changed is read, compared and sent)
                let change = if self.incremental() && !full_due { edit_of(&doc.text, &text) } else { None };
                doc.version += 1; let nv = doc.version;
                if change.is_some() { doc.ranged += 1; } else { doc.ranged = 0; doc.full_at = std::time::Instant::now(); }
                let changes = match change { Some(c) => json!([c]), None => json!([{"text": text.to_string()}]) }; doc.text = text;
                self.notify("textDocument/didChange", json!({"textDocument": {"uri": uri, "version": nv}, "contentChanges": changes}));
                self.pull.due(&uri);
            }
            _ => {}
        }
        true
    }
    /// The version this file has now with the server (None: not open there).
    pub fn version_of(&self, path: &str) -> Option<i32> { self.version_of_uri(&uri_of(path)) }
    pub fn version_of_uri(&self, uri: &str) -> Option<i32> { self.docs.lock().unwrap().get(uri).map(|d| d.version) }
    /// (0.9.1 review) Whether edits this server made for a file apply to the editor's `text`: its copy is `text` and,
    /// when the edits name the version they were made for, that is the current one. A file the server does not have
    /// open: true (it read the disk).
    pub fn edits_fit(&self, path: &str, text: &str, version: Option<i64>) -> bool {
        let d = self.docs.lock().unwrap();
        let Some(doc) = d.get(&uri_of(path)) else { return true };
        doc.text.len() == text.len() && doc.text == text && version.is_none_or(|v| v == doc.version as i64)
    }
    /// Whether it takes edits as ranges (`textDocumentSync` 2, alone or as `change`); before it answered `initialize`,
    /// or with 1 (Full): the whole text.
    pub fn incremental(&self) -> bool { let c = self.caps.lock().unwrap(); let t = &c["textDocumentSync"]; t.as_u64() == Some(2) || t["change"].as_u64() == Some(2) }
    /// The server has this file open (it was told its text).
    /// Whether a file of this folder is open in it.
    fn any_under(&self, dir: &str) -> bool { let pre = format!("{}/", uri_of(dir)); self.docs.lock().unwrap().keys().any(|u| u.starts_with(&pre)) }
    /// Whether it runs a command of this name.
    fn runs(&self, command: &str) -> bool { self.caps.lock().unwrap()["executeCommandProvider"]["commands"].as_array().is_some_and(|c| c.iter().any(|c| c == command)) }
    pub fn has(&self, path: &str) -> bool { self.docs.lock().unwrap().contains_key(&uri_of(path)) }
    pub fn close(&self, path: &str) { let uri = uri_of(path); let mut d = self.docs.lock().unwrap(); if d.remove(&uri).is_some() && self.held.lock().unwrap().is_none() { self.notify("textDocument/didClose", json!({"textDocument": {"uri": uri}})); self.pull.closed(&uri); } }
    pub fn saved(&self, path: &str) { let uri = uri_of(path); let d = self.docs.lock().unwrap(); if d.contains_key(&uri) && self.held.lock().unwrap().is_none() { self.notify("textDocument/didSave", json!({"textDocument": {"uri": uri}})); for u in d.keys() { self.pull.due(u); } } }
    /// Whether it said it can do something (`documentFormattingProvider`, `codeActionProvider`…).
    pub fn can(&self, cap: &str) -> bool { let c = self.caps.lock().unwrap(); !c[cap].is_null() && c[cap] != false }
    /// (0.18.2) How far it is with the project.
    pub fn reading(&self) -> Reading { if self.held.lock().unwrap().is_some() { return Reading::Starting } self.progress.lock().unwrap().state() }
    /// Whether it ended.
    pub fn over(&self) -> bool { self.out.over() }
    /// A server on another machine: (its machine's ID, Tern's process id for it there).
    pub fn remote(&self) -> Option<&(String, String)> { self.remote.as_ref() }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::Relaxed);
        self.pull.end(); let _ = self.put("shutdown", Value::Null, None); self.notify("exit", Value::Null);
        self.kill();
        // (0.18.1) a program behind a script goes on when it hangs, and its output stays open: its end may never come. What is in
        // the queue still goes out (`shutdown`, `exit`)
        self.nobody_waits();
    }
    fn kill(&self) {
        if let Some(c) = self.child.lock().unwrap().as_mut() { let _ = c.kill(); }
        if let Some((_, tid)) = &self.remote { super::remote::proc_kill(tid); }
    }
}

#[derive(Default)]
pub struct Hub { /** (0.18.2) who waits for a remote project's folder to be known; the folder last asked in, per project and group */ asking: Mutex<HashMap<String, Vec<oneshot::Sender<Arc<Server>>>>>, last: Mutex<HashMap<String, String>>,
    /** (0.18.2) what the engines said, for the window */ pub(super) messages: Mutex<super::lsp_state::Messages>,
    /// the window draws suggestions with snippets and semantic colours itself (`lsp_state::capabilities`): engines are told so
    pub own_list: std::sync::atomic::AtomicBool,
    pub servers: Mutex<HashMap<String, Arc<Server>>>, pub status: Mutex<HashMap<String, (String, Status)>>, pub off: std::sync::atomic::AtomicBool,
    /// groups turned off in Settings → Languages & Tools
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
    /// (0.9.1) Settings → Editor "Rust: check with Clippy": rust-analyzer's `check.command` is `clippy` (its warnings as
    /// you save)
    pub rust_clippy: std::sync::atomic::AtomicBool,
    /// (0.18.2) Go: hints in the text (off unless turned on), and each project's build tags
    pub go_hints: std::sync::atomic::AtomicBool,
    pub go_tags: Mutex<HashMap<String, String>>,
    /// (0.18.2) how long a move waits for the engines' import changes (0: 10 s; tests: less)
    pub move_ms: std::sync::atomic::AtomicU64,
    /// (0.18.2) Python: every type problem (`py_all`)
    pub py_all: std::sync::atomic::AtomicBool,
    /// the diagnostics of every file, per server (the Problems list; an editor shows all of a file's)
    pub diags: Mutex<HashMap<String, HashMap<String, Vec<lsp_types::Diagnostic>>>>,
    /// when a server was found missing or failed to start (it is looked for again after a while: installed meanwhile,
    /// the other machine back)
    since: Mutex<HashMap<String, std::time::Instant>>,
    /// when each server ended by itself lately (a crash): started again, unless it keeps crashing
    crashes: Mutex<HashMap<String, Vec<std::time::Instant>>>,
    /// the newest start of each engine: an older one (stopped, and asked for again meanwhile) goes no further. Held while a start
    /// looks whether one runs or starts already
    starts: Mutex<HashMap<String, u64>>,
    /// requests waiting for a server being started (they get it when it runs; dropped when it fails)
    waiting: Mutex<HashMap<String, Vec<oneshot::Sender<Arc<Server>>>>>,
    /// tests: this program stands in for every language's server (also with `off`)
    #[cfg(test)] pub test_bin: Mutex<Option<PathBuf>>,
    /// tests: so many bytes waiting for a server mean that it hangs (0: as shipped)
    #[cfg(test)] pub test_most: std::sync::atomic::AtomicUsize, #[cfg(test)] pub test_pause: std::sync::atomic::AtomicUsize,
    /// tests: helpers are looked for and set up in this folder, with this PATH (never the real ones)
    #[cfg(test)] pub test_install: Mutex<Option<(PathBuf, String)>>,
    /// (0.9.1) why a copy of a server was passed over (too old on PATH: Tern uses its own), per server
    pub notes: Mutex<HashMap<String, String>>,
    /// (0.9.1) the runtime each running server was started with (Settings → Runtimes' kind, the choice then)
    pub started_rt: Mutex<HashMap<String, (String, Option<String>)>>,
    /// (0.9.1) set-ups cancelled by the user: not started again by themselves this session (Install does)
    cancelled: Mutex<std::collections::HashSet<String>>,
}
/// (0.9.1) rust-analyzer's check with Clippy: in its settings (asked with `workspace/configuration`) and its
/// initialization options (read at start).
pub fn rust_clippy_on(s: &mut super::lsp_recipes::Start) {
    let check = json!({"check": {"command": "clippy"}});
    if !s.settings.is_object() { s.settings = json!({}); }
    s.settings["rust-analyzer"]["check"] = check["check"].clone();
    match s.init.as_mut() { Some(i) if i.is_object() => { i["check"] = check["check"].clone(); } _ => s.init = Some(check) }
}
/// (0.18.2) gopls: hints in the text only when they are turned on (Settings), and the project's build tags: without them it reads no
/// file behind a tag (`//go:build integration`), as Go itself does.
pub fn go_settings(s: &mut super::lsp_recipes::Start, hints: bool, tags: &str) {
    // (no `method string` in the text as places to fill in: that is no Go, and gopls then sees no call to help with. The brackets come
    // with the cursor in them, and what the call takes is shown over it)
    let mut g = json!({"semanticTokens": true}); if hints { g["hints"] = json!({"parameterNames": true, "compositeLiteralFields": true}); }
    let tags: Vec<&str> = tags.split([',', ' ']).filter(|t| !t.is_empty()).collect(); if !tags.is_empty() { g["buildFlags"] = json!([format!("-tags={}", tags.join(","))]); }
    s.settings = json!({"gopls": g.clone()}); s.init = Some(g);
}
/// (0.18.2) Python's type problems, all of them (Settings: Few / All), in a project that sets nothing itself. Few, unless asked
/// for: in five files of a big Django project the engines name 33 to 37 types they cannot follow, and none is a mistake.
pub fn py_all(s: &mut super::lsp_recipes::Start) {
    if s.settings["basedpyright"].is_object() { for k in ["python", "basedpyright"] { s.settings[k]["analysis"]["typeCheckingMode"] = json!("recommended"); } return }
    if !s.settings["python"].is_object() { return }
    s.settings["python"]["pyrefly"]["typeCheckingMode"] = json!("default"); if let Some(i) = s.init.as_mut() { i["pyrefly"]["typeCheckingMode"] = json!("default"); }
}
/// Which other servers a remote folder's files get, as its machine said (asked again when its engine is another one).
static THERE: Mutex<Option<HashMap<String, Option<Vec<String>>>>> = Mutex::new(None);
/// (0.9.1) A running helper whose runtime changed since it started: "Restart Eclipse JDT LS to use JDK 21?"
#[derive(Clone, Debug, PartialEq)]
pub struct RtChange { pub key: String, pub label: String, pub runtime: String, pub value: Option<String> }
/// A server for a request: running now, or on its way (started in the background; the receiver gets it when it runs,
/// or is cancelled when it fails).
pub enum Soon { Now(Arc<Server>), Later(oneshot::Receiver<Arc<Server>>) }
impl Soon {
    pub async fn get(self) -> Option<Arc<Server>> { match self { Soon::Now(s) => Some(s), Soon::Later(rx) => rx.await.ok() } }
}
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
/// The renamed files a server wants to hear of (`op`: `willRename`, `didRename`), as it registered.
fn files_param(s: &Server, op: &str, moves: &[(String, String, bool)]) -> Option<Value> {
    let c = s.caps.lock().unwrap(); let filters = c["workspace"]["fileOperations"][op]["filters"].as_array()?;
    let globs: Vec<(Option<bool>, globset::GlobMatcher)> = filters.iter().filter(|f| f["scheme"].as_str().is_none_or(|x| x == "file")).filter_map(|f| {
        let p = &f["pattern"]; let g = globset::GlobBuilder::new(p["glob"].as_str()?).literal_separator(true).case_insensitive(p["options"]["ignoreCase"] == true).build().ok()?.compile_matcher();
        Some((match p["matches"].as_str() { Some("file") => Some(false), Some("folder") => Some(true), _ => None }, g)) }).collect();
    let files: Vec<Value> = moves.iter().filter(|(f, _, dir)| { let p = super::remote::split(f).map_or(f.as_str(), |x| x.1); globs.iter().any(|(d, g)| d.is_none_or(|d| d == *dir) && g.is_match(p)) }).map(|(f, t, _)| json!({"oldUri": uri_of(f), "newUri": uri_of(t)})).collect();
    (!files.is_empty()).then(|| json!({"files": files}))
}
/// How TypeScript's helper is asked what a move changes: it says it only afterwards by itself, and after a question of its own.
const TS_ASK: &str = "typescript.tsserverRequest";
/// The changes TypeScript wants for files about to move, as a workspace edit. It knows a project by a file of it that is open: when
/// none is, one is opened for the question. Waits: not for the window's thread.
fn ts_moves(s: &Server, moves: &[(String, String, bool)], end: std::time::Instant) -> Option<Value> {
    let wanted = files_param(s, "didRename", moves)?; let mut ch = serde_json::Map::new();
    for (from, to) in wanted["files"].as_array()?.iter().filter_map(|f| Some((path_of(f["oldUri"].as_str()?), path_of(f["newUri"].as_str()?)))) {
        let dir = moves.iter().any(|m| m.0 == from && m.2); let code = |p: &String| lang_info(p).is_some_and(|i| i.group == "ts");
        let mine = if !dir { Some(from.clone()) } else if s.any_under(&from) { None } else { super::files::search_files(&from, 500).into_iter().find(code) };
        let opened = mine.filter(|p| !s.has(p)).filter(|p| {
            let text = if super::remote::is_remote(p) { super::remote::text_get(p).ok().flatten() } else { super::fsx::read_file(std::path::Path::new(p)).ok() };
            lang_info(p).zip(text).is_some_and(|(i, t)| s.sync(p, i.lang_id, &t)) });
        let here = |p: &str| super::remote::host_path(p); let far = |p: &str| super::remote::split(&from).map_or(p.to_string(), |(id, _)| super::remote::join(id, p));
        let v = s.request("workspace/executeCommand", json!({"command": TS_ASK, "arguments": ["getEditsForFileRename", {"oldFilePath": here(&from), "newFilePath": here(&to)}]})).within(end);
        if let Some(p) = opened { s.close(&p); }
        for f in v.iter().flat_map(|v| v["body"].as_array().into_iter().flatten()) {
            let Some(name) = f["fileName"].as_str() else { continue };
            let at = |p: &Value| Some(json!({"line": p["line"].as_u64()?.checked_sub(1)?, "character": p["offset"].as_u64()?.checked_sub(1)?}));
            let list = ch.entry(uri_of(&far(name))).or_insert_with(|| json!([])).as_array_mut()?;
            // (two files that move may both name the same import)
            for e in f["textChanges"].as_array().into_iter().flatten() { if let (Some(a), Some(b)) = (at(&e["start"]), at(&e["end"])) { let r = json!({"start": a, "end": b}); if !list.iter().any(|x| x["range"] == r) { list.push(json!({"range": r, "newText": e["newText"]})); } } }
        }
    }
    (!ch.is_empty()).then(|| json!({"changes": ch}))
}
/// The problems a server was asked for are kept beside the ones it sends by itself (rust-analyzer does both).
fn asked_key(key: &str) -> String { format!("{key}#asked") }
/// A server's (errors, warnings) in a list of diagnostics (no severity counts as an error, as the Problems list sorts).
fn sev_counts(v: &[lsp_types::Diagnostic]) -> (usize, usize) {
    v.iter().fold((0, 0), |(e, w), d| match d.severity { Some(lsp_types::DiagnosticSeverity::WARNING) => (e, w + 1), Some(lsp_types::DiagnosticSeverity::INFORMATION) | Some(lsp_types::DiagnosticSeverity::HINT) => (e, w), _ => (e + 1, w) })
}

impl Hub {
    /// The server for a file (started on first use), or None when the language has none or it is not installed.
    pub fn server(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Option<Arc<Server>> {
        let info = lang_info(path)?;
        let Some(folder) = self.folder(root, info.group, path) else { self.folder_soon(root, info, path, tx, None); return None };
        self.start(root, &folder, info, tx, false)
    }
    /// (0.18.2) The folder an engine works in for a file (core/lsp_project.rs), never waited for (None: asked on its machine first).
    /// A file outside the project (a library, the language's own) goes to the engine that was asked last: it led there.
    fn folder(&self, root: &str, group: &str, path: &str) -> Option<String> {
        use super::lsp_project as pr;
        if !path.starts_with(&format!("{}/", root.trim_end_matches('/'))) { return Some(self.last.lock().unwrap().get(&pr::name(root, root, group)).cloned().unwrap_or_else(|| root.to_string())) }
        let f = pr::folder(group, root, path)?;
        let k = pr::name(root, root, group); let mut l = self.last.lock().unwrap(); if l.get(&k) != Some(&f) { l.insert(k, f.clone()); } Some(f)
    }
    /// A project on another machine: its folder is asked there once, then the engine starts; `who` waits for it.
    fn folder_soon(self: &Arc<Self>, root: &str, info: Lang, path: &str, tx: &UnboundedSender<Event>, who: Option<oneshot::Sender<Arc<Server>>>) {
        let k = format!("{root}\n{}\n{}", info.group, path.rsplit_once('/').map_or("", |x| x.0));
        { let mut w = self.asking.lock().unwrap(); let first = !w.contains_key(&k); let l = w.entry(k.clone()).or_default(); l.extend(who); if !first { return } }
        let (me, root, path, tx) = (self.clone(), root.to_string(), path.to_string(), tx.clone());
        std::thread::spawn(move || {
            super::lsp_project::ask(info.group, &root, &path);
            let who = me.asking.lock().unwrap().remove(&k).unwrap_or_default();
            let soon = me.server_soon(&root, &path, &tx); if who.is_empty() { return }
            let s = soon.and_then(|s| futures::executor::block_on(s.get())); if let Some(s) = s { for w in who { let _ = w.send(s.clone()); } }
        });
    }
    /// The key of a file's engine as far as it is known (the status bar; nothing is looked for).
    pub fn key_of(&self, root: &str, group: &str, path: &str) -> String { super::lsp_project::name(root, &super::lsp_project::known(group, root, path), group) }
    /// (0.18.2) A project opened: the engines of its languages that are here start now, so its first question finds them ready. The
    /// one nearest its top of each language; the others with their first file.
    pub fn open_project(self: &Arc<Self>, root: &str, tx: &UnboundedSender<Event>) {
        #[cfg(test)] if self.off.load(Ordering::Relaxed) && self.test_bin.lock().unwrap().is_none() { return }
        #[cfg(not(test))] if self.off.load(Ordering::Relaxed) { return }
        let (me, root, tx) = (self.clone(), root.to_string(), tx.clone());
        // (0.18.2) what comes with Tern is brought where the project is, in the background
        if self.auto_install.load(Ordering::Relaxed) {
            let off: Vec<String> = self.off_groups.lock().unwrap().iter().cloned().collect(); let r = root.clone();
            std::thread::spawn(move || { let _ = super::installs::ask(&r, "general", json!({"off": off})); });
        }
        std::thread::spawn(move || for (g, f) in super::lsp_project::langs(&root) {
            let Some(r) = super::lsp_recipes::recipe(&g) else { continue };
            let _ = me.start(&root, &f, Lang { lang: r.group, lang_id: r.group, group: r.group, label: r.label }, &tx, false);
        });
    }
    /// The other servers a file is given, running (started on first use): Laravel LSP for a Laravel project's PHP.
    pub fn extras(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Vec<Arc<Server>> {
        self.extras_soon(root, path, tx).into_iter().filter_map(|(_, s)| match s { Soon::Now(s) => Some(s), Soon::Later(_) => None }).collect()
    }
    /// The same, with those that start right now (each with its group).
    pub fn extras_soon(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Vec<(&'static str, Soon)> {
        // (they work in the folder of the file's own engine)
        let Some(folder) = lang_info(path).and_then(|i| self.folder(root, i.group, path)) else { return vec![] };
        let list = if super::remote::is_remote(root) { self.remote_extras(&folder, path) } else { extra_info(&folder, path) };
        list.into_iter().filter_map(|i| Some((i.group, self.start(root, &folder, i, tx, false).map(Soon::Now).or_else(|| self.waited(&super::lsp_project::name(root, &folder, i.group)))?))).collect()
    }
    /// Whether the other machine has said which servers its files get (here: always known). Asks it.
    pub fn extras_known(self: &Arc<Self>, root: &str, path: &str) -> bool {
        let Some((g, folder)) = lang_info(path).and_then(|i| Some((i.group, self.folder(root, i.group, path)?))).filter(|(g, f)| super::remote::is_remote(f) && matches!(*g, "php" | "py")) else { return true };
        let _ = self.remote_extras(&folder, path); THERE.lock().unwrap().as_ref().and_then(|m| m.get(&format!("{folder}::{g}"))).is_some_and(|v| v.is_some())
    }
    /// A project on another machine: which other servers its files get is asked there once (in the background).
    fn remote_extras(self: &Arc<Self>, root: &str, path: &str) -> Vec<Lang> {
        let Some(base) = lang_info(path) else { return vec![] };
        // (0.9.1) Laravel LSP for PHP, Ruff for Python: asked once per project and language
        if base.group != "php" && base.group != "py" { return vec![] }
        let mut g = THERE.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
        let key = format!("{root}::{}", base.group);
        match m.get(&key) {
            Some(Some(v)) => {
                // (0.9.1 review) Ruff turned On in Settings → Languages & Tools runs there too without the project's config
                let mut v = v.clone();
                if base.group == "py" && super::lsp_recipes::user_on("ruff") && !v.iter().any(|x| x == "ruff") { v.push("ruff".into()); }
                v.iter().filter_map(|x| super::lsp_recipes::recipe(x)).map(|r| Lang { lang: r.group, lang_id: base.lang_id, group: r.group, label: r.label }).collect()
            }
            Some(None) => vec![],
            None => {
                m.insert(key.clone(), None);
                let (r, p) = (root.to_string(), path.to_string());
                std::thread::spawn(move || { let v = super::remote::call_as::<Vec<String>>(&r, "lsp_extras", json!({"root": r, "path": p})).unwrap_or_default(); THERE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, Some(v)); });
                vec![]
            }
        }
    }
    /// The server of a group in a folder of the project (started on first use; set up first when it is missing and may be, core/installs.rs).
    fn start(self: &Arc<Self>, root: &str, folder: &str, info: Lang, tx: &UnboundedSender<Event>, force: bool) -> Option<Arc<Server>> {
        let key = super::lsp_project::name(root, folder, info.group);
        // (setting it up is for the whole project)
        let ikey = format!("{root}::{}", info.group);
        // (many ask at the same moment: one start)
        let mut starts = self.starts.lock().unwrap();
        if let Some(s) = self.servers.lock().unwrap().get(&key) { return Some(s.clone()) }
        #[cfg(test)] let test_bin = self.test_bin.lock().unwrap().clone();
        #[cfg(not(test))] let test_bin: Option<PathBuf> = None;
        if self.off.load(Ordering::Relaxed) && test_bin.is_none() { return None } // UI tests: no outside processes
        // turned off in Settings
        if self.off_groups.lock().unwrap().contains(info.group) {
            let mut st = self.status.lock().unwrap();
            if !matches!(st.get(&key).map(|x| &x.1), Some(Status::Off)) { st.insert(key.clone(), (info.label.to_string(), Status::Off)); drop(st);
                // (0.18.2) which engine it would be is known all the same: Blade files go to PHP's or to the Laravel helper by it
                if super::lsp_recipes::has_choice(info.group) { let (me, root, folder) = (self.clone(), root.to_string(), folder.to_string()); std::thread::spawn(move || if let Ok(s) = me.look(&root, &folder, info) { me.found(&root, &folder, info.group, &s.bin); }); }
                let _ = tx.unbounded_send(Event::Status(key, info.label.to_string(), Status::Off)); }
            return None
        }
        // missing or failed: looked for again after a while (installed meanwhile with brew or npm, the other Mac back)
        if let Some((_, st)) = self.status.lock().unwrap().get(&key) {
            let failed_setup = self.installs.lock().unwrap().get(&ikey).is_some_and(|t| t.is_some());
            let wait = match st { Status::Missing(_) => MISSING_RETRY, Status::Error(_) if failed_setup => INSTALL_RETRY, Status::Error(_) => ERROR_RETRY, Status::Off => std::time::Duration::from_secs(600), _ => std::time::Duration::ZERO };
            if !wait.is_zero() && self.since.lock().unwrap().get(&key).is_none_or(|t| t.elapsed() < wait) { return None }
        }
        if matches!(self.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting | Status::Installing(_))) { return None }
        let set = |st: Status| { if matches!(st, Status::Missing(_) | Status::Error(_) | Status::Off) { self.since.lock().unwrap().insert(key.clone(), std::time::Instant::now()); } self.status.lock().unwrap().insert(key.clone(), (info.label.to_string(), st.clone())); let _ = tx.unbounded_send(Event::Status(key.clone(), info.label.to_string(), st)); };
        set(Status::Starting);
        static TURN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1); let turn = TURN.fetch_add(1, Ordering::Relaxed); starts.insert(key.clone(), turn); drop(starts);
        // looked for, set up when missing, and started in the background (looking runs programs for their versions, ~45
        // ms; starting spawns a process; setting up downloads): never on the window's thread, which asks at every
        // hover and completion; the open files are given to it when it runs (Status::Running)
        let (me, root, folder, tx, label) = (self.clone(), root.to_string(), folder.to_string(), tx.clone(), info.label);
        let remote = super::remote::is_remote(&root);
        std::thread::spawn(move || {
            let mine = || me.starts.lock().unwrap().get(&key) == Some(&turn);
            // (who waits for a newer start goes on waiting)
            let give_up = || if me.starts.lock().unwrap().get(&key).is_none_or(|t| *t == turn) { me.fail_waiters(&key) };
            let st = |s: Status| { if !mine() { return } if matches!(s, Status::Missing(_) | Status::Error(_) | Status::Off) { me.since.lock().unwrap().insert(key.clone(), std::time::Instant::now()); } me.status.lock().unwrap().insert(key.clone(), (label.to_string(), s.clone())); me.fail_waiters(&key); let _ = tx.unbounded_send(Event::Status(key.clone(), label.to_string(), s)); };
            // (stopped meanwhile: the project closed)
            let still = || mine() && matches!(me.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting | Status::Installing(_)));
            let look = || me.look(&root, &folder, info);
            let mut found = look();
            // (0.9.1) a copy passed over for its version: said (the helpers' menu, Settings)
            let note_of = |f: &Result<super::lsp_recipes::Start, String>| match f { Ok(s) => s.note.clone(), Err(e) => e.split_once(" — ").map(|x| x.1.to_string()) };
            if let Some(n) = note_of(&found) { me.notes.lock().unwrap().insert(key.clone(), n); }
            // missing: set up where the project is, once per session (Install in the status bar or Settings again)
            if let Err(e) = &found {
                // (0.18.2) offered: when the person said yes on that machine; one that comes with Tern: waited for while it comes
                let auto = me.auto_install.load(Ordering::Relaxed) && me.may_set_up(&root, info.group);
                let cancelled = me.cancelled.lock().unwrap().contains(&ikey);
                if e.starts_with("not-installed") && (force || (auto && !cancelled && may_auto_install(&mut me.installs.lock().unwrap(), &ikey, INSTALL_RETRY))) {
                    if force { me.installs.lock().unwrap().insert(ikey.clone(), None); me.cancelled.lock().unwrap().remove(&ikey); me.say_yes(&root, info.group); }
                    match me.install_and_look(&root, info.group, &st, &still) {
                        Ok(()) => found = look(),
                        // an older Tern on the other machine cannot set servers up: missing, as before
                        Err(x) if x.contains("does not know") => {}
                        // stopped (the project closed): set up again by itself next time
                        Err(x) if x == "Stopped" => { me.installs.lock().unwrap().remove(&ikey); found = Err(x) }
                        // (0.9.1) cancelled (Cancel, here or on another device): missing again, not set up again by
                        // itself this session; Install does
                        Err(x) if x == "Cancelled" => { me.cancelled.lock().unwrap().insert(ikey.clone()); found = Err(format!("not-installed:{}", info.label)) }
                        // failed: Install / Try again at once, or the next file of the language after INSTALL_RETRY
                        Err(x) => { me.installs.lock().unwrap().insert(ikey.clone(), Some(std::time::Instant::now())); found = Err(x) }
                    }
                }
            }
            if let Ok(x) = &found { me.found(&root, &folder, info.group, &x.bin); }
            // (0.18.2) by the name of the engine that was found, where a language has several
            let info = Lang { label: found.as_ref().ok().filter(|_| super::lsp_recipes::has_choice(info.group) && test_bin.is_none()).and_then(|x| super::lsp_recipes::product_of(info.group, &x.bin)).map_or(info.label, |r| r.label), ..info };
            let mut start = match found {
                Ok(x) => x,
                Err(e) if e.starts_with("not-needed") => { st(Status::Off); return }
                // an older Tern on the other machine knows only PHP's, TypeScript's, Python's and Rust's
                Err(e) if remote && e.starts_with("no language server for") => { st(Status::Error(format!("The other machine runs an older Tern: update Tern there for {}", info.label))); return }
                Err(e) => { st(if e.contains("not-installed") { Status::Missing(e.split("not-installed:").nth(1).unwrap_or(&e).trim().to_string()) } else { Status::Error(e) }); return }
            };
            if !still() { give_up(); return }
            if info.group == "rs" && me.rust_clippy.load(Ordering::Relaxed) { rust_clippy_on(&mut start); }
            if info.group == "go" { go_settings(&mut start, me.go_hints.load(Ordering::Relaxed), me.go_tags.lock().unwrap().get(&root).map_or("", String::as_str)); }
            if info.group == "py" && me.py_all.load(Ordering::Relaxed) { py_all(&mut start); }
            match &start.rt { Some(rt) => { me.started_rt.lock().unwrap().insert(key.clone(), rt.clone()); } None => { me.started_rt.lock().unwrap().remove(&key); } }
            if remote {
                // its group in the name: the other machine tells it about changes on its disk (`lsp-<group>-…`)
                let tid = format!("lsp-{}-{}", info.group, super::store::uid());
                let args: Vec<String> = start.args.clone();
                match super::remote::proc_open(&tid, &folder, &start.bin.to_string_lossy(), &args) {
                    Ok((w, r)) => { let (id, _) = super::remote::split(&root).unwrap(); let host_root = super::remote::host_path(&folder);
                        if me.launch(key.clone(), turn, info, Box::new(w), Box::new(r), None, Some((id.to_string(), tid)), &host_root, start.init, start.settings, &tx).is_none() { give_up(); return } me.start_next_to(&root, &folder, info.group, &tx); }
                    Err(e) => st(Status::Error(e)),
                }
                return
            }
            let mut cmd = Command::new(&start.bin); cmd.args(&start.args).current_dir(&folder).env("PATH", super::lsp_recipes::login_path()).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
            for (k, v) in &start.env { cmd.env(k, v); }
            let mut child = match cmd.spawn() { Ok(c) => c, Err(e) => { st(Status::Error(e.to_string())); return } };
            let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else { let _ = child.kill(); st(Status::Error("no pipes to the server".into())); return };
            // stopped (the project closed) while it was being looked for: not started after all
            if !still() { let _ = child.kill(); let _ = child.wait(); give_up(); return }
            // (0.18.2) what it writes as errors is kept with its log (the reason of a crash)
            if let Some(e) = child.stderr.take() { let (me, key, tx, pid) = (Arc::downgrade(&me), key.clone(), tx.clone(), child.id()); std::thread::spawn(move || {
                let mut r = BufReader::new(e); let mut l = vec![];
                loop { l.clear(); match (&mut r).take(64 << 10).read_until(b'\n', &mut l) { Ok(n) if n > 0 => {} _ => return } if let Some(me) = me.upgrade() { let l = String::from_utf8_lossy(&l); me.heard(&key, label, 4, &l, vec![], None, &tx); let s = super::lsp_state::reads_line(&l).and_then(|_| me.servers.lock().unwrap().get(&key).filter(|s| s.pid == Some(pid)).cloned()); if let Some(s) = s { me.wrote(&s, &l, &tx); } } }
            }); }
            #[cfg(test)] std::thread::sleep(std::time::Duration::from_millis(me.test_pause.load(Ordering::Relaxed) as u64));
            if me.launch(key.clone(), turn, info, Box::new(stdin), Box::new(stdout), Some(child), None, &folder, start.init, start.settings, &tx).is_none() { give_up(); return }
            me.start_next_to(&root, &folder, info.group, &tx);
        });
        None
    }
    /// What works next to an engine starts with it (ty next to Pyrefly, Ruff, the Laravel helper), not at the first question.
    fn start_next_to(self: &Arc<Self>, root: &str, folder: &str, group: &str, tx: &UnboundedSender<Event>) {
        let ext = match group { "py" => "py", "php" => "php", _ => return }; let path = format!("{folder}/_.{ext}");
        let list = if super::remote::is_remote(root) { self.remote_extras(folder, &path) } else { extra_info(folder, &path) };
        for i in list { let _ = self.start(root, folder, i, tx, false); }
    }
    /// Where a group's engine is for a folder of a project, on the project's machine. Waits.
    fn look(&self, root: &str, folder: &str, info: Lang) -> Result<super::lsp_recipes::Start, String> {
        use super::lsp_recipes::{find_under, login_path, servers_dir, Start};
        let java = self.java_home.lock().unwrap().get(root).cloned().unwrap_or_default();
        #[cfg(test)] { if let Some(b) = self.test_bin.lock().unwrap().clone() { return Ok(Start { bin: b, ..Default::default() }) }
            if let Some((dir, path)) = self.test_install.lock().unwrap().clone() { return find_under(info.group, root, folder, &java, &dir, &path) } }
        if !super::remote::is_remote(root) { return find_under(info.group, root, folder, &java, &servers_dir(), &login_path()) }
        let v = super::remote::call(root, "lsp_server", json!({"lang": info.lang, "root": folder, "top": root, "java_home": java}))?;
        Ok(Start { bin: PathBuf::from(v[0].as_str().unwrap_or_default()), args: v[1].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default(), init: Some(v[2].clone()).filter(|x| !x.is_null()), settings: v.get(3).cloned().unwrap_or(Value::Null), env: vec![],
            // (0.9.1; an older Tern there sends neither)
            note: v.get(4).and_then(|n| n.as_str()).map(str::to_string), rt: v.get(5).and_then(|r| serde_json::from_value(r.clone()).ok()) })
    }
    /// (0.18.2) A tool was set up, removed, turned on or off, or another engine chosen: what runs and is no longer the one to use
    /// stops, and what uses a tool that was just set up (`ids`); what is here and does not run starts. For every open project of that
    /// machine: its tools are theirs all. In the background.
    pub fn tools_changed(self: &Arc<Self>, root: &str, ids: &[&str], tx: &UnboundedSender<Event>) {
        if super::installs::is_off(super::golint::ID, root) { self.forget_lint(Some(root)); }
        let (me, opened, tx, ids) = (self.clone(), root.to_string(), tx.clone(), ids.iter().map(|i| i.to_string()).collect::<Vec<_>>());
        std::thread::spawn(move || {
            let machine = |r: &str| super::remote::split(r).map(|x| x.0.to_string()); let there = machine(&opened); let new = |id: &str| ids.iter().any(|i| i == id);
            // (which helpers a file gets there is asked again)
            if there.is_some() { if let Some(m) = THERE.lock().unwrap().as_mut() { m.retain(|k, _| machine(k) != there); } }
            let mut keys: Vec<String> = me.status.lock().unwrap().keys().chain(me.servers.lock().unwrap().keys()).filter(|k| super::lsp_project::parts(k).is_some_and(|p| machine(p.0) == there)).cloned().collect(); keys.sort(); keys.dedup();
            for key in keys {
                let Some((root, rel, g)) = super::lsp_project::parts(&key) else { continue }; let root = root.to_string(); let Some(r) = super::lsp_recipes::recipe(g) else { continue };
                let folder = if rel.is_empty() { root.clone() } else { format!("{root}/{rel}") }; let info = Lang { lang: r.group, lang_id: "", group: r.group, label: r.label };
                // (what only works next to another engine goes with it: ty next to Pyrefly, the Laravel helper next to Intelephense)
                let engine = |g: &'static str| me.look(&root, &folder, Lang { lang: g, lang_id: "", group: g, label: "" }).ok().and_then(|s| super::lsp_recipes::product_of(g, &s.bin)).map_or("", |r| r.id);
                let alone = match g { "ty" => engine("py") != "pyrefly", "laravel" => engine("php") == "phpantom", _ => false };
                let now = Some(()).filter(|_| !alone).and_then(|_| me.look(&root, &folder, info).ok()).and_then(|s| super::lsp_recipes::product_of(g, &s.bin).map(|r| (r, s.bin)));
                let runs = me.servers.lock().unwrap().get(&key).cloned();
                // (what an engine reads or runs besides itself: Django's types, Go)
                let uses = |id: &str| new(id) || g == "go" && new("go-sdk") || matches!(g, "py" | "ty") && new("django-stubs");
                if let (Some(s), Some((r, bin))) = (&runs, &now) { if s.label == r.label && !uses(r.id) { me.found(&root, &folder, r.group, bin); me.start_next_to(&root, &folder, g, &tx); continue } }
                if now.is_none() { super::lsp_recipes::set_in_use(&folder, r.group, None); }
                me.stop_key(&key); me.since.lock().unwrap().remove(&key); let _ = tx.unbounded_send(Event::Status(key.clone(), String::new(), Status::Stopped));
                if now.is_some() { let _ = me.start(&root, &folder, info, &tx, false); }
            }
            me.open_project(&opened, &tx);
        });
    }
    /// (0.18.2) An engine was found for a folder: what works next to it starts too, and a file is given to the right one from now on.
    fn found(self: &Arc<Self>, root: &str, folder: &str, group: &'static str, bin: &std::path::Path) {
        if !super::lsp_recipes::has_choice(group) { return }
        #[cfg(test)] if self.test_bin.lock().unwrap().is_some() { return }
        let ty = || super::lsp_recipes::recipe("ty").is_some_and(|r| self.look(root, folder, Lang { lang: "ty", lang_id: "python", group: "ty", label: r.label }).is_ok());
        if super::lsp_recipes::found_engine(folder, group, bin, ty) && super::remote::is_remote(root) { if let Some(m) = THERE.lock().unwrap().as_mut() { m.remove(&format!("{folder}::{group}")); } }
    }
    /// The person's yes to a group's helper, kept on the project's machine (an older Tern there has no such list).
    fn say_yes(&self, root: &str, group: &str) {
        // (that machine knows which engine the person chose there)
        if super::remote::is_remote(root) { let _ = super::installs::ask(root, "allow", json!({"group": group})); } else { let _ = super::installs::allow_group(group); }
    }
    /// Whether a group's helper may be set up now on the project's machine (`installs::host_call` "allowed").
    fn may_set_up(&self, root: &str, group: &str) -> bool {
        super::installs::ask(root, "allowed", json!({"group": group})).is_ok_and(|v| v == true)
    }
    /// Set a group's server up where the project is (here, or the other machine), its steps shown as the status.
    fn install_and_look(&self, root: &str, group: &str, st: &dyn Fn(Status), still: &dyn Fn() -> bool) -> Result<(), String> {
        let remote = super::remote::is_remote(root);
        #[cfg(test)] let test_install = self.test_install.lock().unwrap().clone();
        #[cfg(not(test))] let test_install: Option<(PathBuf, String)> = None;
        let state = |start: bool| -> Result<super::lsp_recipes::InstallState, String> {
            if let (Some((dir, path)), true) = (&test_install, start) { return super::lsp_recipes::install_start_in(group, dir.clone(), path.clone()) }
            if !remote { return if start { super::lsp_recipes::install_start(group, root) } else { Ok(super::lsp_recipes::install_state(group)) } }
            super::remote::call_as(root, if start { "lsp_install" } else { "lsp_install_state" }, json!({"group": group, "root": root}))
        };
        let mut s = state(true)?;
        let t0 = std::time::Instant::now();
        loop {
            match s.state.as_str() { "done" => return Ok(()), "failed" => return Err(s.error.unwrap_or_else(|| "The set-up failed".into())), "none" => return Err("The set-up did not start".into()), _ => {} }
            if self.cancelled.lock().unwrap().contains(&format!("{root}::{group}")) { return Err("Cancelled".into()) }
            if !still() {
                // (0.9.1) Cancel: the set-up stops for everyone waiting for it; the project closed: one waiter less
                if self.cancelled.lock().unwrap().contains(&format!("{root}::{group}")) { return Err("Cancelled".into()) }
                if !remote { super::lsp_recipes::install_cancel(group); } else { let _ = super::remote::call(root, "lsp_install_cancel", json!({"group": group})); } return Err("Stopped".into()) }
            if t0.elapsed() > std::time::Duration::from_secs(900) { if !remote { super::lsp_recipes::install_cancel(group); } else { let _ = super::remote::call(root, "lsp_install_cancel", json!({"group": group})); } return Err("The set-up took more than 15 minutes".into()) }
            st(Status::Installing(s.step.clone()));
            std::thread::sleep(std::time::Duration::from_millis(400));
            s = state(false)?;
        }
    }
    /// Set a server up now (Install in the status bar or Settings: the person's yes, kept where the project is): tried
    /// again even after it failed, and started once it is there.
    pub fn install_now(self: &Arc<Self>, root: &str, info: Lang, tx: &UnboundedSender<Event>) {
        let ikey = format!("{root}::{}", info.group); self.installs.lock().unwrap().remove(&ikey); self.cancelled.lock().unwrap().remove(&ikey);
        // every folder of the project that waits for it
        let mut keys: Vec<String> = self.status.lock().unwrap().keys().filter(|k| super::lsp_project::parts(k).is_some_and(|(r, _, g)| r == root && g == info.group)).cloned().collect(); if keys.is_empty() { keys.push(ikey); }
        for key in keys {
            self.status.lock().unwrap().remove(&key); self.since.lock().unwrap().remove(&key);
            let rel = super::lsp_project::parts(&key).map_or("", |p| p.1); let _ = self.start(root, &if rel.is_empty() { root.to_string() } else { format!("{root}/{rel}") }, info, tx, true);
        }
    }
    /// (0.9.1) Cancel a helper's set-up (the status bar, the helpers' menu, Settings): stopped where it runs (this Mac
    /// or the project's machine), for every project and device waiting for it; what it set up so far never counts.
    /// The file's language then shows "not installed" with Install; it is not set up again by itself this session.
    pub fn cancel_install(&self, root: &str, group: &str) {
        let key = format!("{root}::{group}");
        self.cancelled.lock().unwrap().insert(key);
        #[cfg(test)] if self.test_install.lock().unwrap().is_some() { super::lsp_recipes::install_cancel_now(group); return }
        if super::remote::is_remote(root) { let (r, g) = (root.to_string(), group.to_string()); std::thread::spawn(move || { let _ = super::remote::call(&r, "lsp_install_cancel", json!({"group": g, "force": true})); }); }
        else { super::lsp_recipes::install_cancel_now(group); }
    }
    /// Whether the user cancelled this helper's set-up this session.
    pub fn was_cancelled(&self, root: &str, group: &str) -> bool { self.cancelled.lock().unwrap().contains(&format!("{root}::{group}")) }
    /// (0.9.1) The project's running helpers whose runtime choice (Settings → Runtimes, or Claude's tern_runtimes)
    /// changed since they started, asked where the project is. Waits: not for the window's thread.
    pub fn runtime_changes(&self, root: &str) -> Vec<RtChange> {
        // (each in its own folder: a project may have several virtualenvs)
        let mut folders: Vec<String> = self.running(root).iter().map(|(k, _)| super::lsp_project::parts(k).map_or("", |p| p.1).to_string()).collect(); folders.sort(); folders.dedup();
        folders.iter().flat_map(|f| self.runtime_changes_in(root, f)).collect()
    }
    fn runtime_changes_in(&self, root: &str, rel: &str) -> Vec<RtChange> {
        let top = root; let root = &if rel.is_empty() { top.to_string() } else { format!("{top}/{rel}") };
        let running: Vec<(String, &'static str, &'static str, (String, Option<String>))> = self.running(top).into_iter().filter(|(k, _)| super::lsp_project::parts(k).is_some_and(|p| p.1 == rel)).collect::<Vec<_>>().into_iter().filter_map(|(k, s)| self.started_rt.lock().unwrap().get(&k).cloned().map(|rt| (k, s.group, s.label, rt))).collect();
        if running.is_empty() { return vec![] }
        let now: HashMap<String, (String, Option<String>, String)> = if super::remote::is_remote(root) {
            let groups: Vec<&str> = running.iter().map(|x| x.1).collect();
            super::remote::call_as::<HashMap<String, Option<(String, Option<String>, String)>>>(root, "lsp_runtime", json!({"root": root, "groups": groups})).unwrap_or_default().into_iter().filter_map(|(g, v)| v.map(|v| (g, v))).collect()
        } else {
            running.iter().filter_map(|x| super::lsp_recipes::runtime_choice(root, x.1).map(|(k, v)| { let l = super::lsp_recipes::runtime_label(&k, v.as_deref()); (x.1.to_string(), (k, v, l)) })).collect()
        };
        running.into_iter().filter_map(|(key, group, label, (kind, was))| { let (k, v, l) = now.get(group)?; (*k == kind && *v != was).then(|| RtChange { key, label: label.to_string(), runtime: l.clone(), value: v.clone() }) }).collect()
    }
    /// The server for a file, or the promise of it while it is being started (None: there is none). Never waits.
    pub fn server_soon(self: &Arc<Self>, root: &str, path: &str, tx: &UnboundedSender<Event>) -> Option<Soon> {
        if let Some(s) = self.server(root, path, tx) { return Some(Soon::Now(s)) }
        let info = lang_info(path)?;
        let Some(folder) = self.folder(root, info.group, path) else { let (stx, srx) = oneshot::channel(); self.folder_soon(root, info, path, tx, Some(stx)); return Some(Soon::Later(srx)) };
        self.waited(&super::lsp_project::name(root, &folder, info.group))
    }
    /// A server by its key when it runs by now, or as soon as the start that is on its way has it running.
    fn waited(&self, key: &str) -> Option<Soon> {
        // (in this order with launch and the failures: a server that runs or fails meanwhile is never missed)
        let mut w = self.waiting.lock().unwrap();
        if let Some(s) = self.servers.lock().unwrap().get(key) { return Some(Soon::Now(s.clone())) }
        if !matches!(self.status.lock().unwrap().get(key).map(|x| x.1.clone()), Some(Status::Starting)) { return None }
        let (stx, srx) = oneshot::channel(); w.entry(key.to_string()).or_default().push(stx);
        Some(Soon::Later(srx))
    }
    /// A start failed: the requests waiting for it hear it (after its status is set).
    fn fail_waiters(&self, key: &str) { self.waiting.lock().unwrap().remove(key); }
    /// Whether a server for this file's language is being looked for or started (asked for, not running yet).
    pub fn starting(&self, root: &str, path: &str) -> bool {
        let Some(info) = lang_info(path) else { return false };
        let key = self.key_of(root, info.group, path);
        !self.servers.lock().unwrap().contains_key(&key) && matches!(self.status.lock().unwrap().get(&key).map(|x| x.1.clone()), Some(Status::Starting | Status::Installing(_)))
    }
    /// Talk to a started server: keep it, read its messages and initialize it. None: its project was closed, or it was started again, while
    /// it started (`turn`: which start this is): it is ended.
    #[allow(clippy::too_many_arguments)]
    fn launch(self: &Arc<Self>, key: String, turn: u64, info: Lang, stdin: Box<dyn Write + Send>, stdout: Box<dyn Read + Send>, child: Option<Child>, remote: Option<(String, String)>, root: &str, init: Option<Value>, settings: Value, tx: &UnboundedSender<Event>) -> Option<Arc<Server>> {
        let pending: Arc<Waiting> = Default::default();
        let rid = remote.as_ref().map(|r| r.0.clone());
        let pid = child.as_ref().map(|c| c.id());
        #[cfg(test)] let most = self.test_most.load(Ordering::Relaxed);
        #[cfg(not(test))] let most = 0;
        let out = Queue::new(if most > 0 { most } else { QUEUE_MOST }); Server::writer(out.clone(), stdin, rid.clone());
        let folder = root.trim_end_matches('/').to_string();
        let srv = Arc::new_cyclic(|me| Server { me: me.clone(), again: Default::default(), progress: Default::default(), folder, pull: Default::default(), out: out.clone(), held: Mutex::new(Some(vec![])), child: Mutex::new(child), remote, next: AtomicI64::new(1), pending: pending.clone(), docs: Default::default(), lost_seen: Default::default(), asked: Default::default(), label: info.label, stopping: Default::default(), group: info.group, pid, caps: Mutex::new(Value::Null), settings });
        // its end is taken in once: its output closed, or it hung (then not on the thread that found out: it holds locks)
        let end: Arc<dyn Fn() + Send + Sync> = { let (me, s, key, tx, once) = (Arc::downgrade(self), Arc::downgrade(&srv), key.clone(), tx.clone(), std::sync::atomic::AtomicBool::new(false)); let label = info.label;
            // (forgotten first: who hears that it ended and asks again gets another one)
            Arc::new(move || if !once.swap(true, Ordering::Relaxed) { if let Some(me) = me.upgrade() { me.ended(&key, &s, label, &tx); } if let Some(s) = s.upgrade() { s.let_go(); } }) };
        { let (end, s) = (end.clone(), Arc::downgrade(&srv)); let _ = out.hung.set(Box::new(move || { let (end, s) = (end.clone(), s.clone()); std::thread::spawn(move || {
            if let Some(s) = s.upgrade() { s.kill(); }
            end();
        }); })); }
        // (kept before anything is asked of it or heard from it: who closes the project finds it here, or takes its turn away first)
        { let starts = self.starts.lock().unwrap(); if starts.get(&key) != Some(&turn) { drop(starts); srv.stop(); srv.let_go(); return None } self.servers.lock().unwrap().insert(key.clone(), srv.clone()); }
        if let Some((_, tid)) = &srv.remote { let (me, s, tx) = (Arc::downgrade(self), Arc::downgrade(&srv), tx.clone()); super::remote::proc_errors(tid, Box::new(move |l| if let (Some(me), Some(s)) = (me.upgrade(), s.upgrade()) { me.wrote(&s, l, &tx); })); }
        // read the server's messages
        let (s2, tx2, key2, me, asked) = (Arc::downgrade(&srv), tx.clone(), key.clone(), self.clone(), srv.asked.clone());
        std::thread::spawn(move || {
            let mut r = BufReader::new(stdout);
            loop {
                let mut len = 0usize;
                loop { let mut l = String::new(); if r.read_line(&mut l).unwrap_or(0) == 0 { end(); return } let l = l.trim(); if l.is_empty() { break } if let Some(v) = l.strip_prefix("Content-Length:") { len = v.trim().parse().unwrap_or(0); } }
                let mut buf = vec![0u8; len]; if r.read_exact(&mut buf).is_err() { end(); return }
                let Ok(m) = serde_json::from_slice::<Value>(&buf) else { continue };
                // from a server on another Mac: its file URIs are that Mac's files here (text that mentions a path is left as it is)
                let m = match &rid { Some(id) => map_uris(m, &|u| u.strip_prefix("file:///").map(|r| format!("file:///tern-remote/{id}/{r}"))), None => m };
                let method = m["method"].as_str().unwrap_or("");
                if let (Some(id), "") = (m["id"].as_i64(), method) { // a response
                    Server::answered(&s2, &pending, &asked, id, &m); continue
                }
                if m.get("id").is_none() && method != "textDocument/publishDiagnostics" { let Some(s) = s2.upgrade() else { return }; me.noted(&s, &key2, method, &m["params"], &tx2); continue }
                if method == "textDocument/publishDiagnostics" { if let Ok(p) = serde_json::from_value::<lsp_types::PublishDiagnosticsParams>(m["params"].clone()) {
                    // (0.18.2) found in an older text than the server has by now: not used, the newer ones come
                    if p.version.is_some_and(|v| s2.upgrade().and_then(|s| s.version_of(&path_of(p.uri.as_str()))).is_some_and(|now| v < now)) { continue }
                    // kept per server (the Problems list; a file with two servers shows both's)
                    me.set_diags(&path_of(p.uri.as_str()), &key2, p.diagnostics.clone());
                    let _ = tx2.unbounded_send(Event::Diagnostics(p.uri.to_string(), p.diagnostics)); } continue }
                if m.get("id").is_some() { // a request from the server: answer what a simple client answers
                    let Some(s) = s2.upgrade() else { return };
                    me.asked(&s, &key2, method, &m, &tx2);
                }
            }
        });
        let root_uri = format!("file://{}", enc(root));
        let caps = super::lsp_state::capabilities(self.own_list.load(Ordering::Relaxed));
        let rx = srv.request("initialize", json!({"processId": if srv.remote.is_some() { Value::Null } else { json!(std::process::id()) }, "rootUri": root_uri, "rootPath": root, "workspaceFolders": [{"uri": root_uri, "name": root.rsplit('/').next().unwrap_or("")}], "capabilities": caps, "initializationOptions": init}));
        let (me, s3, tx3, key3, label, root3, group) = (self.clone(), Arc::downgrade(&srv), tx.clone(), key.clone(), info.label.to_string(), root.to_string(), info.group);
        std::thread::spawn(move || {
            match futures::executor::block_on(rx) {
                Ok(Ok(v)) => { let Some(s) = s3.upgrade() else { return };
                    *s.caps.lock().unwrap() = v["capabilities"].clone();
                    if s.can("diagnosticProvider") { me.pull(&s, &key3, &tx3); }
                    s.progress.lock().unwrap().started(group, s.label); s.begin(true);
                    // a server here hears about changes on this disk; one on another machine from that machine (host.rs)
                    if s.remote.is_none() { let (a, b) = (s3.clone(), s3.clone()); super::lsp_files::watch_for_server(root3, group, move || a.upgrade().is_some_and(|s| !s.stopping.load(Ordering::Relaxed)), move |p| { if let Some(s) = b.upgrade() { s.notify("workspace/didChangeWatchedFiles", p); } }); }
                    let _ = tx3.unbounded_send(Event::Status(key3.clone(), label, Status::Running));
                    drop(s);
                    // until the project is read once: what changes by the time alone (an engine that never said it) is said too
                    loop { let Some(s) = s3.upgrade().filter(|s| !s.stopping.load(Ordering::Relaxed)) else { return }; let (news, ready) = { let mut p = s.progress.lock().unwrap(); (p.news(), p.state() == Reading::Ready) }; drop(s);
                        if news { let _ = tx3.unbounded_send(Event::Reading); } if ready { return } std::thread::sleep(std::time::Duration::from_millis(200)); } }
                Ok(Err(e)) => { if let Some(s) = s3.upgrade() { s.begin(false); } let _ = tx3.unbounded_send(Event::Status(key3, label, Status::Error(e))); }
                Err(_) => {}
            }
        });
        // the requests that waited for it
        for w in self.waiting.lock().unwrap().remove(&key).unwrap_or_default() { let _ = w.send(srv.clone()); }
        Some(srv)
    }
    /// Ask for a server's problems from now on (it does not send them by itself).
    fn pull(self: &Arc<Self>, s: &Arc<Server>, key: &str, tx: &UnboundedSender<Event>) { let open = s.docs.lock().unwrap().keys().cloned().collect(); s.pull.start(Arc::downgrade(s), Arc::downgrade(self), asked_key(key), tx.clone(), open); }
    /// (0.18.2) What a server tells without a question: how far it is with the project, its messages.
    fn noted(&self, s: &Arc<Server>, key: &str, method: &str, p: &Value, tx: &UnboundedSender<Event>) {
        let mut g = s.progress.lock().unwrap();
        match method {
            "$/progress" => g.told(&p["token"], &p["value"]),
            "indexingStarted" | "intelephense/indexingStarted" => g.own("own", true),
            "indexingEnded" | "intelephense/indexingEnded" => g.own("own", false),
            "experimental/serverStatus" => { if let Some(q) = p["quiescent"].as_bool() { g.own("own", !q); } drop(g); if p["health"] == "error" { if let Some(t) = p["message"].as_str() { self.heard(key, s.label, 1, t, vec![], None, tx); } } return self.told_reading(s, tx) }
            "language/status" => match p["type"].as_str() { Some("Starting") => g.own("own", true), Some("ServiceReady" | "Started") => g.own("own", false), Some("Error") => { drop(g); return self.heard(key, s.label, 1, p["message"].as_str().unwrap_or(""), vec![], None, tx) } _ => {} },
            "window/showMessage" => { drop(g); return self.heard(key, s.label, p["type"].as_u64().unwrap_or(3).clamp(1, 4) as u8, p["message"].as_str().unwrap_or(""), vec![], None, tx) }
            "window/logMessage" => { drop(g); return self.heard(key, s.label, 4, p["message"].as_str().unwrap_or(""), vec![], None, tx) }
            _ => return,
        }
        drop(g); self.told_reading(s, tx);
    }
    /// A line of what a server writes as errors: one says there how far it is with the project.
    fn wrote(&self, s: &Server, line: &str, tx: &UnboundedSender<Event>) { if let Some(on) = super::lsp_state::reads_line(line) { s.progress.lock().unwrap().own("own", on); self.told_reading(s, tx); } }
    fn told_reading(&self, s: &Server, tx: &UnboundedSender<Event>) { let news = s.progress.lock().unwrap().news(); if news { let _ = tx.unbounded_send(Event::Reading); } }
    /// (0.18.2) A server's question to the editor. One Tern does not know gets the protocol's error, never an empty answer.
    fn asked(self: &Arc<Self>, s: &Arc<Server>, key: &str, method: &str, m: &Value, tx: &UnboundedSender<Event>) {
        let p = &m["params"]; let reply = |none: Value| Reply::new(Arc::downgrade(s), m["id"].clone(), none);
        let result = match method {
            // its settings, section by section (basedpyright asks for "python" and gets the virtualenv)
            "workspace/configuration" => json!(p["items"].as_array().map(|a| a.iter().map(|it| section(&s.settings, it["section"].as_str())).collect::<Vec<_>>()).unwrap_or_default()),
            // a code action's command asks the editor to change files (applied there, like a rename's edits; the answer is what became of it)
            "workspace/applyEdit" => { let _ = tx.unbounded_send(Event::ApplyEdit(p["edit"].clone(), reply(json!({"applied": false, "failureReason": "The editor did not apply it"})))); return }
            "window/showDocument" => { let _ = tx.unbounded_send(Event::Show(p.clone(), reply(json!({"success": false})))); return }
            "window/showMessageRequest" => { let c: Vec<String> = p["actions"].as_array().into_iter().flatten().filter_map(|a| a["title"].as_str().map(str::to_string)).take(8).collect(); return self.heard(key, s.label, p["type"].as_u64().unwrap_or(3).clamp(1, 3) as u8, p["message"].as_str().unwrap_or(""), c, Some(reply(Value::Null)), tx) }
            "window/workDoneProgress/create" => { s.progress.lock().unwrap().announced(&p["token"]); Value::Null }
            "client/registerCapability" | "client/unregisterCapability" => { super::lsp_state::registered(&mut s.caps.lock().unwrap(), p, method == "client/registerCapability"); if s.can("diagnosticProvider") { self.pull(s, key, tx); } let _ = tx.unbounded_send(Event::Reading); Value::Null }
            "workspace/workspaceFolders" => { let u = format!("file://{}", enc(&s.folder)); json!([{"uri": u, "name": s.folder.rsplit('/').next().unwrap_or("")}]) }
            "workspace/diagnostic/refresh" => { let d: Vec<String> = s.docs.lock().unwrap().keys().cloned().collect(); for u in d { s.pull.due(&u); } Value::Null }
            "workspace/inlayHint/refresh" | "workspace/semanticTokens/refresh" => { let _ = tx.unbounded_send(Event::Refresh(key.to_string(), method.split('/').nth(1).unwrap_or("").to_string())); Value::Null }
            "workspace/codeLens/refresh" | "workspace/foldingRange/refresh" | "workspace/inlineValue/refresh" => Value::Null,
            _ => return s.send(json!({"jsonrpc": "2.0", "id": m["id"], "error": {"code": -32601, "message": format!("{method} is not supported")}})),
        };
        s.send(json!({"jsonrpc": "2.0", "id": m["id"], "result": result}));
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
    /// (0.9.1 review) Whether a helper's edits of an open file apply to the editor's `text`: every server that has it
    /// open was told this text (no edit waits to be sent), and a version the edits name is one a server has now.
    /// False: the edits were made for an older text; applying them would corrupt the file.
    pub fn edit_fits(&self, path: &str, text: &str, version: Option<i64>) -> bool {
        let all: Vec<Arc<Server>> = self.servers.lock().unwrap().values().filter(|s| s.has(path)).cloned().collect();
        all.iter().all(|s| s.edits_fit(path, text, None)) && version.is_none_or(|_| all.is_empty() || all.iter().any(|s| s.edits_fit(path, text, version)))
    }
    /// The running server for a file of any project (the deepest project folder that holds it).
    pub fn server_of(&self, path: &str) -> Option<Arc<Server>> {
        let g = lang_info(path)?.group;
        let m = self.servers.lock().unwrap();
        // (the one that has the file open; else the one whose folder is nearest above it)
        m.iter().filter(|(k, _)| super::lsp_project::parts(k).is_some_and(|(r, rel, gr)| gr == g && path.strip_prefix(r.trim_end_matches('/')).and_then(|p| p.strip_prefix('/')).is_some_and(|p| rel.is_empty() || p.strip_prefix(rel).is_some_and(|x| x.starts_with('/'))))).max_by_key(|(k, s)| (s.has(path), k.len())).map(|(_, s)| s.clone())
    }
    /// (0.18.2) Files that are about to be renamed or moved (from, to, is a folder): the engines that want to change the project's
    /// texts for it (imports) are asked first. None: none of them does, nothing is waited for. The answer waits up to 10 s (not for the
    /// window's thread): the changes, and the engines that did not answer in that time.
    pub fn will_rename(&self, root: &str, moves: &[(String, String, bool)]) -> Option<impl FnOnce() -> (Option<Value>, Vec<&'static str>) + Send + use<>> {
        let asked: Vec<(Arc<Server>, Option<Answer>)> = self.running(root).into_iter().filter_map(|(_, s)| match files_param(&s, "willRename", moves) {
            Some(f) => { let a = s.request("workspace/willRenameFiles", f); Some((s, Some(a))) }
            None => (s.runs(TS_ASK) && files_param(&s, "didRename", moves).is_some()).then_some((s, None)),
        }).collect();
        let moves = moves.to_vec(); let limit = std::time::Duration::from_millis(match self.move_ms.load(Ordering::Relaxed) { 0 => 10_000, n => n });
        (!asked.is_empty()).then(|| move || {
            let end = std::time::Instant::now() + limit;
            // each file from the first engine that changes it: two that know the same language would make its changes twice, and one of
            // them may know files the other does not (a .vue file that imports a .ts file)
            let mut out: Vec<Value> = vec![]; let mut had: Vec<String> = vec![]; let mut late = vec![];
            for (s, a) in asked {
                let got = match a { Some(a) => a.within(end), None => ts_moves(&s, &moves, end) };
                if got.is_none() && std::time::Instant::now() >= end { late.push(s.label); }
                let Some(v) = got else { continue };
                let new: Vec<Value> = v["changes"].as_object().into_iter().flatten().map(|(u, e)| json!({"textDocument": {"uri": u, "version": null}, "edits": e})).chain(v["documentChanges"].as_array().cloned().unwrap_or_default())
                    .filter(|d| d["textDocument"]["uri"].as_str().is_none_or(|u| !had.contains(&path_of(u)))).collect();
                had.extend(new.iter().filter_map(|d| d["textDocument"]["uri"].as_str().map(path_of))); out.extend(new);
            }
            ((!had.is_empty()).then(|| json!({"documentChanges": out})), late)
        })
    }
    /// They were renamed or moved.
    pub fn did_rename(&self, root: &str, moves: &[(String, String, bool)]) { for (_, s) in self.running(root) { if let Some(f) = files_param(&s, "didRename", moves) { s.notify("workspace/didRenameFiles", f); } } }
    /// The project's servers that have a file open.
    pub fn having(&self, root: &str, path: &str) -> Vec<Arc<Server>> { let pre = format!("{root}::"); self.servers.lock().unwrap().iter().filter(|(k, s)| k.starts_with(&pre) && s.has(path)).map(|x| x.1.clone()).collect() }
    /// A file's tab closed: every server that has it open is told (didClose); it reads the file from disk again.
    pub fn closed(&self, path: &str) { let all: Vec<Arc<Server>> = self.servers.lock().unwrap().values().cloned().collect(); for s in all { s.close(path); } }
    /// A server's problems leave the list with it.
    fn forget_diags(&self, key: &str) { let also = asked_key(key); let mut d = self.diags.lock().unwrap(); d.retain(|_, f| { f.remove(key); f.remove(&also); !f.is_empty() }); let mut c = self.counts.lock().unwrap(); c.remove(key); c.remove(&also); }
    /// A file's diagnostics from one server (`key`: "<root>::<group>"), and that server's counts kept with them (only
    /// files in its project count, as in the Problems list).
    pub fn set_diags(&self, path: &str, key: &str, diags: Vec<lsp_types::Diagnostic>) {
        let mut d = self.diags.lock().unwrap();
        let inside = super::lsp_project::parts(key).is_some_and(|(r, _, _)| path.starts_with(&format!("{}/", r.trim_end_matches('/'))));
        let old = d.get(path).and_then(|f| f.get(key)).map(|v| sev_counts(v)).unwrap_or((0, 0));
        let new = sev_counts(&diags);
        if diags.is_empty() { if let Some(f) = d.get_mut(path) { f.remove(key); if f.is_empty() { d.remove(path); } } } else { d.entry(path.to_string()).or_default().insert(key.to_string(), diags); }
        if inside { let mut c = self.counts.lock().unwrap(); let e = c.entry(key.to_string()).or_default(); e.0 = (e.0 + new.0).saturating_sub(old.0); e.1 = (e.1 + new.1).saturating_sub(old.1); }
    }
    /// (0.18.2) A file was typed in: its problems move with their text, until its engines have looked at the new one (golangci-lint only
    /// looks after the next save). `a`..`b` of the old text became `a`..`c`. How many it has.
    pub fn moved_diags(&self, path: &str, a: lsp_types::Position, b: lsp_types::Position, c: lsp_types::Position) -> usize {
        let mut d = self.diags.lock().unwrap(); let Some(by) = d.get_mut(path) else { return 0 };
        // (a place inside what was replaced goes to its start; the end of one to the new end)
        let to = |p: &mut lsp_types::Position, end: bool| {
            if (p.line, p.character) < (a.line, a.character) || !end && (p.line, p.character) == (a.line, a.character) && a != b { return }
            if (p.line, p.character) >= (b.line, b.character) { if p.line == b.line { p.character = c.character + (p.character - b.character); } p.line = c.line + (p.line - b.line); } else { *p = if end { c } else { a }; }
        };
        for x in by.values_mut().flatten() { let one = x.range.start == x.range.end; to(&mut x.range.start, false); to(&mut x.range.end, !one); if x.range.end < x.range.start { x.range.end = x.range.start; } }
        by.values().map(Vec::len).sum()
    }
    /// (0.18.2) What golangci-lint said about a folder of the project (`core::golint`): it takes the place of what it said before.
    /// The files whose problems changed.
    pub fn set_lint(&self, root: &str, dir: &str, problems: Vec<(String, Vec<lsp_types::Diagnostic>)>) -> Vec<String> {
        let key = format!("{root}::{}", super::golint::GROUP); let parent = |p: &str| p.rsplit_once('/').map(|x| x.0.to_string());
        let mut files: Vec<String> = self.diags.lock().unwrap().iter().filter(|(p, by)| by.contains_key(&key) && parent(p).as_deref() == Some(dir)).map(|(p, _)| p.clone()).collect();
        for (p, _) in &problems { if !files.contains(p) { files.push(p.clone()); } }
        let mut new: HashMap<String, Vec<lsp_types::Diagnostic>> = problems.into_iter().collect();
        for p in &files { self.set_diags(p, &key, new.remove(p).unwrap_or_default()); }
        files
    }
    /// It is turned off, removed, or the project closed: its problems go.
    pub fn forget_lint(&self, root: Option<&str>) {
        let end = format!("::{}", super::golint::GROUP);
        let keys: Vec<String> = self.counts.lock().unwrap().keys().filter(|k| k.ends_with(&end) && root.is_none_or(|r| k.strip_suffix(&end) == Some(r))).cloned().collect();
        for k in keys { self.forget_diags(&k); }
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
        // (one that is being started loses its turn first: it is never kept after this)
        self.starts.lock().unwrap().remove(key); let s = self.servers.lock().unwrap().remove(key);
        if let Some(s) = s { s.stop(); }
        self.status.lock().unwrap().remove(key); self.forget_diags(key);
    }
    /// Stop a project's servers (when it closes or sleeps), or all.
    pub fn stop_root(&self, root: Option<&str>) {
        self.forget_lint(root);
        // being started or set up: not any more (the start sees it and does not go on)
        self.starts.lock().unwrap().retain(|k, _| !root.is_none_or(|r| k.starts_with(&format!("{r}::"))));
        let gone: Vec<(String, Arc<Server>)> = self.servers.lock().unwrap().extract_if(|k, _| root.is_none_or(|r| k.starts_with(&format!("{r}::")))).collect();
        for (k, s) in gone { s.stop(); self.status.lock().unwrap().remove(&k); self.forget_diags(&k); }
        self.status.lock().unwrap().retain(|k, v| !(root.is_none_or(|r| k.starts_with(&format!("{r}::"))) && matches!(v.1, Status::Starting | Status::Installing(_))));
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
import sys, json, os, re, threading, time
from urllib.parse import quote, unquote
LOG = os.path.join(os.path.dirname(os.path.abspath(sys.argv[0])), 'log')
docs = {}; root = '/'; ASKED = {}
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
def at(text, pos):
    ls = text.split('\n'); ln = min(pos['line'], len(ls) - 1)
    return sum(len(l) + 1 for l in ls[:ln]) + idx(ls[ln], pos['character'])
def defs_of(w):
    out = []
    for u, t in docs.items():
        for n, l in enumerate(t.split('\n')):
            mm = re.search(r'function\s+' + re.escape(w) + r'(?!\w)', l)
            if w and mm: out.append((u, n, u16(l[:mm.end() - len(w)]), u16(l[:mm.end()])))
    return out
def item(w, d):
    u, n, a, b = d; r = {'start': {'line': n, 'character': a}, 'end': {'line': n, 'character': b}}
    return {'name': w, 'kind': 12, 'uri': u, 'range': r, 'selectionRange': r, 'detail': os.path.basename(path(u))}
def caller_at(t, n):
    ls = t.split('\n')
    for k in range(n, -1, -1):
        mm = re.search(r'function\s+(\w+)', ls[k])
        if mm: return mm.group(1)
    return None
while True:
    m = read(); meth = m.get('method'); p = m.get('params') or {}
    td = p.get('textDocument') or {}
    log({'m': meth, 'uri': td.get('uri'), 'changes': p.get('changes') if meth == 'workspace/didChangeWatchedFiles' else None, 'text': td.get('text'), 'id': m.get('id') if meth else None, 'cancel': p.get('id') if meth == '$/cancelRequest' else None, 'reply': None if meth else m, 'root': path(p['rootUri']) if meth == 'initialize' else None})
    if meth is None: continue
    if meth == 'test/send': send(p); continue
    if meth == 'test/err': sys.stderr.write(p['line'] + '\n'); sys.stderr.flush(); continue
    if meth == 'test/never': continue
    # what a test says it answers (answers.json next to it): {method: value}; {'in': [..]} one after another, 'wait': seconds first, 'later': the same while it answers others, 'fail': an error
    AF = os.path.join(os.path.dirname(LOG), 'answers.json'); A = json.load(open(AF)) if os.path.exists(AF) else {}
    if meth in A and 'id' in m:
        v = A[meth]; log({'m': 'ask:' + meth, 'params': p, 'doc': docs.get(td.get('uri'))}); ASKED[meth] = ASKED.get(meth, 0) + 1
        if isinstance(v, dict) and 'in' in v: v = v['in'][min(ASKED[meth], len(v['in'])) - 1]
        if isinstance(v, dict) and 'wait' in v: time.sleep(v['wait']); v = v['value']
        if isinstance(v, dict) and 'fail' in v: send({'jsonrpc': '2.0', 'id': m['id'], 'error': {'code': v.get('code', -32603), 'message': v['fail']}}); continue
        if isinstance(v, dict) and 'later' in v: threading.Timer(v['later'], send, [{'jsonrpc': '2.0', 'id': m['id'], 'result': v['value']}]).start(); continue
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': v}); continue
    if meth == 'initialize':
        sync = 1 if os.path.exists(os.path.join(os.path.dirname(LOG), 'sync-full')) else 2
        TS = os.path.exists(os.path.join(os.path.dirname(LOG), 'ts-moves'))
        root = path(p['rootUri']); send({'jsonrpc': '2.0', 'id': m['id'], 'result': {'capabilities': {'textDocumentSync': {'openClose': True, 'change': sync}, 'definitionProvider': True, 'renameProvider': True, 'referencesProvider': True, 'codeActionProvider': True, 'documentFormattingProvider': True, 'typeDefinitionProvider': True, 'callHierarchyProvider': True, 'inlayHintProvider': True, **({'diagnosticProvider': {'interFileDependencies': True, 'workspaceDiagnostics': False}} if os.path.exists(os.path.join(os.path.dirname(LOG), 'pull')) else {}), 'workspace': {'fileOperations': {k: {'filters': [{'scheme': 'file', 'pattern': {'glob': '**/*.{php,inc}', 'matches': 'file'}}]} for k in (('didRename',) if TS else ('willRename', 'didRename'))}}, **({'executeCommandProvider': {'commands': ['typescript.tsserverRequest']}} if TS else {}), **A.get('caps', {})}}})
    elif meth == 'textDocument/didOpen':
        docs[td['uri']] = td['text']
        send({'jsonrpc': '2.0', 'method': 'textDocument/publishDiagnostics', 'params': {'uri': uri(path(td['uri'])), 'diagnostics': [{'range': {'start': {'line': 0, 'character': 0}, 'end': {'line': 0, 'character': 1}}, 'message': 'seen'}]}})
    elif meth == 'textDocument/didChange':
        t = docs.get(td['uri'], '')
        for c in p['contentChanges']:
            if 'range' in c: a = at(t, c['range']['start']); b = at(t, c['range']['end']); t = t[:a] + c['text'] + t[b:]
            else: t = c['text']
        docs[td['uri']] = t
        log({'m': 'applied', 'uri': td['uri'], 'doc': t, 'ranged': all('range' in c for c in p['contentChanges']), 'sent': sum(len(c['text']) for c in p['contentChanges']), 'version': td.get('version')})
    elif meth == 'textDocument/prepareCallHierarchy':
        w = word(docs.get(td['uri'], ''), p['position']['line'], p['position']['character'])
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': [item(w, d) for d in defs_of(w)[:1]]})
    elif meth == 'callHierarchy/incomingCalls':
        w = p['item']['name']; got = {}
        for u, t in docs.items():
            for n, l in enumerate(t.split('\n')):
                for mm in re.finditer(r'(?<![\w$>])' + re.escape(w) + r'\(', l):
                    if re.search(r'function\s+$', l[:mm.start()]): continue
                    c = caller_at(t, n)
                    if c: got.setdefault(c, []).append({'start': {'line': n, 'character': u16(l[:mm.start()])}, 'end': {'line': n, 'character': u16(l[:mm.start()]) + len(w)}})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': [{'from': item(c, defs_of(c)[0]), 'fromRanges': r} for c, r in got.items() if defs_of(c)]})
    elif meth == 'callHierarchy/outgoingCalls':
        w = p['item']['name']; got = {}
        for u, n0, _, _ in defs_of(w)[:1]:
            ls = docs[u].split('\n')
            for n in range(n0 + 1, len(ls)):
                if re.search(r'function\s+\w', ls[n]): break
                for mm in re.finditer(r'(\w+)\(', ls[n]):
                    c = mm.group(1)
                    if defs_of(c): got.setdefault(c, []).append({'start': {'line': n, 'character': u16(ls[n][:mm.start()])}, 'end': {'line': n, 'character': u16(ls[n][:mm.start()]) + len(c)}})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': [{'to': item(c, defs_of(c)[0]), 'fromRanges': r} for c, r in got.items()]})
    elif meth == 'textDocument/inlayHint':
        # a parameter name before a number given to a call, a type after a variable given a number
        ls = docs.get(td['uri'], '').split('\n'); r = p['range']; res = []
        log({'m': 'inlay-range', 'range': r})
        for n in range(r['start']['line'], min(r['end']['line'] + 1, len(ls))):
            l = ls[n]
            for mm in re.finditer(r'\w+\((\d+)', l): res.append({'position': {'line': n, 'character': u16(l[:mm.start(1)])}, 'label': 'n:', 'kind': 2, 'paddingRight': True})
            for mm in re.finditer(r'\$(\w+) = \d', l): res.append({'position': {'line': n, 'character': u16(l[:mm.end(1)])}, 'label': ': int', 'kind': 1})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': res})
    elif meth == 'textDocument/diagnostic':
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': {'kind': 'full', 'items': [{'range': r, 'message': 'wrong'} for r in occ(docs.get(td['uri'], ''), 'wrong')]}})
    elif meth == 'workspace/willRenameFiles':
        # every `use <old name>;` of the project follows
        ch = {}
        for f in p['files']:
            a, b = [os.path.splitext(os.path.basename(path(f[k])))[0] for k in ('oldUri', 'newUri')]
            for dp, _, fs in os.walk(root):
                for n in fs:
                    e = [{'range': r, 'newText': b} for r in occ(open(os.path.join(dp, n), encoding='utf-8').read(), a)] if n.endswith('.php') else []
                    if e: ch.setdefault(uri(os.path.join(dp, n)), []).extend(e)
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': {'changes': ch} if ch else None})
    elif meth == 'workspace/executeCommand' and p['command'] == 'typescript.tsserverRequest':
        # as TypeScript's own: lines and columns from 1, plain paths, and nothing while no file is open
        g = p['arguments'][1]; a, b = [os.path.splitext(os.path.basename(g[k]))[0] for k in ('oldFilePath', 'newFilePath')]; body = []
        for dp, _, fs in os.walk(root) if docs else []:
            for n in fs:
                e = [{'start': {'line': r['start']['line'] + 1, 'offset': r['start']['character'] + 1}, 'end': {'line': r['end']['line'] + 1, 'offset': r['end']['character'] + 1}, 'newText': b} for r in occ(open(os.path.join(dp, n), encoding='utf-8').read(), a)] if n.endswith('.php') else []
                if e: body.append({'fileName': os.path.join(dp, n), 'textChanges': e})
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': {'type': 'response', 'success': True, 'body': body}})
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
    elif meth == 'textDocument/codeAction' and 'source.organizeImports' in (p.get('context') or {}).get('only', []):
        # (0.9.1) Organize Imports "sorts" by turning every `UNSORTED` into `SORTED`
        t = docs.get(td['uri'], ''); ed = []
        for n, l in enumerate(t.split('\n')):
            for mm in re.finditer(r'UNSORTED', l): ed.append({'range': {'start': {'line': n, 'character': u16(l[:mm.start()])}, 'end': {'line': n, 'character': u16(l[:mm.end()])}}, 'newText': 'SORTED'})
        # (0.18.2) as PHPantom: a second action, made for the same text, takes the lines with `UNUSED` out
        gone = [{'range': {'start': {'line': n, 'character': 0}, 'end': {'line': n + 1, 'character': 0}}, 'newText': ''} for n, l in enumerate(t.split('\n')) if 'UNUSED' in l]
        send({'jsonrpc': '2.0', 'id': m['id'], 'result': [{'title': n, 'kind': 'source.organizeImports', 'edit': {'changes': {td['uri']: e}}} for n, e in [('Remove all unused imports', gone), ('Organize Imports', ed)] if e]})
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
    /// was missing (looked for again every 30 s, ~45 ms) or failed (a process started every
    /// 2 minutes), that ran there, and typing stuttered. Looking and starting run in the background.
    #[test]
    fn a_server_is_looked_for_and_started_off_the_callers_thread() {
        let dir = std::env::temp_dir().join(format!("tern-lsp-bg-{}", std::process::id())); let _ = std::fs::remove_dir_all(&dir); std::fs::create_dir_all(&dir).unwrap();
        let root = std::fs::canonicalize(&dir).unwrap().to_string_lossy().to_string(); let f = format!("{root}/a.py");
        let hub = Arc::new(Hub::default()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let n0 = super::super::lsp_recipes::LOOKED.with(|c| c.get());
        let t0 = std::time::Instant::now();
        for _ in 0..50 { let _ = hub.server(&root, &f, &tx); }
        assert_eq!(super::super::lsp_recipes::LOOKED.with(|c| c.get()), n0, "never looked for on the caller's thread");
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
    /// (0.18.1) A server that starts and does not read yet keeps nobody waiting (typing in the window waited for it up to 0.6 s),
    /// gets nothing before it answered `initialize`, and then the file once, as it is by then, before what was asked.
    #[test]
    fn a_server_that_does_not_read_yet_keeps_nobody_waiting() {
        let bin = fake::server("slow"); let slow = bin.with_file_name("slow-lsp");
        std::fs::write(&slow, format!("#!/bin/sh\nsleep 2\nexec '{}'\n", bin.display())).unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&slow, std::fs::Permissions::from_mode(0o755)).unwrap();
        let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().to_string(); let (a, b) = (format!("{root}/a.php"), format!("{root}/b.php"));
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(slow);
        let (tx, _rx) = futures::channel::mpsc::unbounded();
        let srv = started(&hub, &root, &a, &tx).expect("started");
        // (much more than a pipe holds)
        let mut t = format!("<?php\nfunction greet() {{}}\n{}", "// filler line\n".repeat(70_000));
        let at = std::time::Instant::now();
        srv.sync(&a, "php", &t); srv.sync(&b, "php", "<?php\n"); srv.close(&b);
        let old = srv.request("textDocument/formatting", json!({"textDocument": {"uri": uri_of(&a)}}));
        for i in 0..20 { t.insert(6 + i, 'x'); srv.sync(&a, "php", &t); }
        let def = srv.request("textDocument/definition", json!({"textDocument": {"uri": uri_of(&a)}, "position": {"line": 1, "character": 31}}));
        assert!(at.elapsed() < std::time::Duration::from_millis(1500), "waited {:?}", at.elapsed());
        let r = futures::executor::block_on(def).unwrap().unwrap(); assert_eq!(r.as_array().map(|x| x.len()), Some(1), "asked after the file was opened: {r}");
        assert_eq!(futures::executor::block_on(old).unwrap(), Err(STALE_EDIT.to_string()), "asked for an older text");
        let l = fake::log(&bin); let m: Vec<&str> = l.iter().filter_map(|x| x["m"].as_str()).filter(|m| *m != "workspace/didChangeConfiguration").collect();
        assert_eq!(m, ["initialize", "initialized", "textDocument/didOpen", "textDocument/formatting", "textDocument/definition"], "one didOpen, and nothing of the closed file");
        assert_eq!(l.iter().find(|x| x["m"] == "textDocument/didOpen").unwrap()["text"].as_str(), Some(t.as_str()), "with the newest text");
        // and from then on edit by edit
        t.insert(6, 'y'); srv.sync(&a, "php", &t); let l = fake::wait(&bin, "the edit", |l| l.iter().any(|m| m["m"] == "applied"));
        assert_eq!(l.iter().find(|m| m["m"] == "applied").unwrap()["doc"].as_str(), Some(t.as_str()));
        hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// (0.18.1) An answer that comes while a text is given to the server (`sync` holds the documents, then looks who waits): the
    /// two locks were taken the other way round, and Tern's window stood still for ever.
    #[test]
    fn an_answer_during_an_edit_stops_nobody() {
        let bin = fake::server("lock-order"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let srv = started(&hub, &root, &a, &tx).expect("started"); srv.sync(&a, "php", "<?php\n");
        let (stx, srx) = oneshot::channel(); srv.pending.lock().unwrap().insert(999, stx); srv.asked.lock().unwrap().insert(999, (uri_of(&a), srv.version_of(&a).unwrap(), EDIT_REQUESTS[0]));
        // as `sync` does: the documents first. The answer is taken in meanwhile, up to where it needs them
        let docs = srv.docs.lock().unwrap(); let s2 = srv.clone(); let t = std::thread::spawn(move || Server::answered(&Arc::downgrade(&s2), &s2.pending, &s2.asked, 999, &json!({"id": 999, "result": null})));
        let t0 = std::time::Instant::now(); while srv.pending.try_lock().map_or(true, |p| p.contains_key(&999)) { assert!(t0.elapsed().as_secs() < 10, "who waits is locked while it waits for the documents"); std::thread::sleep(std::time::Duration::from_millis(2)); }
        drop(docs); t.join().unwrap(); assert!(futures::executor::block_on(srx).unwrap().is_ok());
        hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// A stand-in with one open file, running: (its program, the project, the file, the hub, the server, what it tells).
    fn stand_in(name: &str, pull: bool) -> (PathBuf, String, String, Arc<Hub>, Arc<Server>, futures::channel::mpsc::UnboundedReceiver<Event>) {
        let bin = fake::server(name); if pull { std::fs::write(bin.with_file_name("pull"), "").unwrap(); }
        let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap(); let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let srv = started(&hub, &root, &a, &tx).expect("started"); srv.sync(&a, "php", "<?php\n"); assert!(event(&mut rx, |e| matches!(e, Event::Status(_, _, Status::Running))).is_some()); (bin, root, a, hub, srv, rx)
    }
    /// The next event that is this one (the others are passed over).
    fn event(rx: &mut futures::channel::mpsc::UnboundedReceiver<Event>, f: impl Fn(&Event) -> bool) -> Option<Event> { for _ in 0..500 { while let Ok(Some(e)) = rx.try_next() { if f(&e) { return Some(e) } } std::thread::sleep(std::time::Duration::from_millis(10)); } None }
    /// (0.18.2) An engine that dropped a question because something changed meanwhile (Pyrefly at every change on the disk) is asked it again:
    /// a rename with only the other engine's half was "Renamed". Not when the file itself changed, not for ever, and not after a real error.
    #[test]
    fn a_question_the_engine_dropped_is_asked_again() {
        let (bin, _root, a, _hub, srv, _rx) = stand_in("again", false); srv.sync(&a, "php", "<?php one\n"); let uri = uri_of(&a);
        let says = |v: Value| std::fs::write(bin.with_file_name("answers.json"), json!({"textDocument/rename": v, "textDocument/hover": v}).to_string()).unwrap(); let dropped = json!({"fail": "Request is canceled due to a change", "code": -32800});
        let good = json!({"changes": {(uri.clone()): [{"range": {"start": {"line": 0, "character": 6}, "end": {"line": 0, "character": 9}}, "newText": "two"}]}});
        let ask = |m: &str| futures::executor::block_on(srv.request(m, json!({"textDocument": {"uri": uri}, "position": {"line": 0, "character": 7}, "newName": "two"}))).unwrap(); let asked = |m: &str| fake::log(&bin).iter().filter(|l| l["m"] == format!("ask:{m}")).count();
        says(json!({"in": [dropped, good]})); let r = ask("textDocument/rename").unwrap(); assert_eq!(edit_versions(&r), [(a.clone(), srv.version_of(&a).map(|v| v as i64))]); assert_eq!(asked("textDocument/rename"), 2);
        says(json!({"fail": "no", "code": -32603})); assert_eq!(ask("textDocument/hover"), Err("no".into())); assert_eq!(asked("textDocument/hover"), 1, "a real error is said at once");
        says(dropped.clone()); assert_eq!(ask("textDocument/hover"), Err(BUSY.into())); assert_eq!(asked("textDocument/hover"), 4, "not for ever");
        // both engines, one of them never answers: nothing is renamed, never a half
        assert_eq!(futures::executor::block_on(super::super::lsp_ask::rename_by(vec![srv.clone()], &a, 0, 7, "two")), Err(BUSY.into()));
        // the file changed since: the question was about another text
        says(json!({"in": [null, null, null, null, {"wait": 0.4, "value": {"fail": "x", "code": -32801}}, 1]})); let r = srv.request("textDocument/hover", json!({"textDocument": {"uri": uri}})); std::thread::sleep(std::time::Duration::from_millis(100)); srv.sync(&a, "php", "<?php three\n"); assert!(futures::executor::block_on(r).unwrap().is_err()); assert!(srv.pending.lock().unwrap().is_empty());
    }
    /// (0.18.2) Nobody waits for an answer any more (the next key): the server is told, or never asked when the question had not
    /// gone out. And an older text, sent late by another thread, never takes the place of a newer one.
    #[test]
    fn what_nobody_waits_for_is_cancelled_and_an_older_text_is_not_sent() {
        let (bin, _root, a, hub, srv, _rx) = stand_in("cancel", false);
        let ask = srv.request("test/never", json!({})); fake::wait(&bin, "the question", |l| l.iter().any(|m| m["m"] == "test/never")); let id = ask.id.load(Ordering::Relaxed); drop(ask);
        fake::wait(&bin, "that nobody waits", |l| l.iter().any(|m| m["m"] == "$/cancelRequest" && m["cancel"] == id)); assert!(srv.pending.lock().unwrap().is_empty());
        let old = Text::new("<?php old\n".into()); assert!(srv.sync(&a, "php", "<?php new\n")); let v = srv.version_of(&a);
        assert_eq!(futures::executor::block_on(srv.ask(&a, "php", &old, "textDocument/hover", json!({}))), Err(STALE_ASK.to_string())); assert_eq!(srv.version_of(&a), v, "the newer text stays");
        let now = Text::new("<?php new\n".into()); assert!(srv.sync(&a, "php", "<?php new\n") && srv.sync(&a, "php", &now), "the same text is no older one");
        drop(srv); hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
        // before it answered `initialize`: never asked
        let q = Queue::new(QUEUE_MOST); q.put(json!({"id": 7, "method": "x"}), |_| true); assert!(q.take_back(7) && !q.take_back(7) && q.list.lock().unwrap().bytes == 0);
    }
    /// (0.18.2) What a server asks the editor gets a true answer: an edit says what became of it, a question Tern does not know gets
    /// the protocol's error, and one the window drops is not taken for done. Its messages are kept; how far it is, is known.
    #[test]
    fn a_servers_questions_get_true_answers() {
        let (bin, root, _a, hub, srv, mut rx) = stand_in("asks", false); let say = |m: Value| srv.notify("test/send", m);
        let reply = |id: i64| fake::wait(&bin, "the answer", |l| l.iter().any(|m| m["reply"]["id"] == id)).iter().find(|m| m["reply"]["id"] == id).unwrap()["reply"].clone();
        say(json!({"id": 501, "method": "workspace/applyEdit", "params": {"edit": {"changes": {}}}})); let Some(Event::ApplyEdit(_, r)) = event(&mut rx, |e| matches!(e, Event::ApplyEdit(..))) else { panic!() }; r.applied(Some("no")); assert_eq!(reply(501)["result"], json!({"applied": false, "failureReason": "no"}));
        say(json!({"id": 502, "method": "workspace/applyEdit", "params": {"edit": {"changes": {}}}})); drop(event(&mut rx, |e| matches!(e, Event::ApplyEdit(..)))); assert_eq!(reply(502)["result"]["applied"], false, "dropped is not done");
        say(json!({"id": 503, "method": "workspace/notKnown", "params": {}})); let r = reply(503); assert!(r["error"]["code"] == -32601 && r.get("result").is_none(), "{r}");
        say(json!({"id": 504, "method": "workspace/workspaceFolders"})); assert_eq!(reply(504)["result"][0]["uri"], uri_of(&root));
        say(json!({"id": 505, "method": "window/showMessageRequest", "params": {"type": 2, "message": "Import the project?", "actions": [{"title": "Yes"}, {"title": "No"}]}}));
        let Some(Event::Said(id)) = event(&mut rx, |e| matches!(e, Event::Said(_))) else { panic!() }; let m = hub.message(id).unwrap(); assert_eq!((m.level, m.text.as_str(), m.choices.len()), (2, "Import the project?", 2)); hub.answer(id, Some("Yes")); assert_eq!(reply(505)["result"], json!({"title": "Yes"}));
        say(json!({"method": "window/logMessage", "params": {"type": 1, "message": "a detail"}})); say(json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": "begin", "title": "Indexing", "percentage": 12}}}));
        assert!((0..300).any(|_| { std::thread::sleep(std::time::Duration::from_millis(10)); srv.reading().words().as_deref() == Some("Reading project… 12 %") }), "{:?}", srv.reading()); assert!(event(&mut rx, |e| matches!(e, Event::Reading)).is_some());
        assert_eq!((hub.said(&root, 3).len(), hub.said(&root, 4).iter().filter(|m| m.text == "a detail").count()), (1, 1), "a log is only shown when asked for");
        say(json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": "end"}}})); assert!((0..300).any(|_| { std::thread::sleep(std::time::Duration::from_millis(10)); srv.reading() == Reading::Ready }));
        drop(srv); hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// (0.18.2) What a key changed, found from the pieces both texts share.
    #[test]
    fn an_edit_is_found_without_reading_the_whole_text() {
        // (the same answer as for two whole strings, wherever pieces begin and end)
        let mut seed = 7u64; let mut rnd = |n: usize| { seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (seed >> 33) as usize % n.max(1) };
        let bits = ["a", "bb", "\n", "\r\n", "\r", "é", "😀", "    let x = 1;\n", "{", "}"];
        let mut s = (0..4000).map(|_| bits[rnd(bits.len())]).collect::<String>(); let mut rope = Rope::from_str(&s);
        for i in 0..600 {
            let (old, was) = (s.clone(), rope.clone()); let snap = |t: &str, mut i: usize| { while !t.is_char_boundary(i) { i -= 1; } i };
            for _ in 0..1 + rnd(2) { let a = snap(&s, rnd(s.len() + 1)); let b = snap(&s, (a + rnd(if i % 9 == 0 { 3000 } else { 4 })).min(s.len())).max(a); let new: String = (0..rnd(4)).map(|_| bits[rnd(bits.len())]).collect();
                s.replace_range(a..b, &new); rope.remove(a..b); rope.insert(a, &new); }
            assert_eq!(rope_change(&was, &rope).map(|(p, e, e2)| (p, e, s[p..e2].to_string())), byte_change(&old, &s).map(|(p, e, t)| (p, e, t.to_string())), "{i}"); assert_eq!(edit_of(&was, &rope), text_change(&old, &s), "{i}");
            // (the same text built anew shares nothing with it)
            assert_eq!(rope_change(&was, &Rope::from_str(&s)).is_none(), old == s);
        }
        let big = Rope::from_str(&"fn total() -> u32 { 1 }\n".repeat(200_000)); let mut now = big.clone(); now.insert(2_400_000, "x"); let t0 = std::time::Instant::now();
        for _ in 0..20 { assert_eq!(rope_change(&big, &now).map(|c| c.2 - c.0), Some(1)); } let each = t0.elapsed() / 20; println!("4.8 MB, a letter: {each:?}"); assert!(each < std::time::Duration::from_millis(20), "{each:?}");
    }
    /// Problems stay at their text while it is typed in, until the engine has looked again.
    #[test]
    fn problems_move_with_their_text() {
        let h = Hub::default(); let p = |line, character| lsp_types::Position { line, character }; let d = |a, b| lsp_types::Diagnostic { range: lsp_types::Range { start: a, end: b }, ..Default::default() };
        h.set_diags("/p/a.go", "/p::golangci", vec![d(p(1, 4), p(1, 8)), d(p(3, 0), p(3, 5)), d(p(5, 2), p(5, 2))]); let at = |h: &Hub| h.file_diags("/p/a.go").iter().map(|x| (x.range.start.line, x.range.start.character, x.range.end.line, x.range.end.character)).collect::<Vec<_>>();
        assert_eq!(h.moved_diags("/p/a.go", p(1, 2), p(1, 2), p(1, 3)), 3); assert_eq!(at(&h), [(1, 5, 1, 9), (3, 0, 3, 5), (5, 2, 5, 2)], "a letter before it");
        h.moved_diags("/p/a.go", p(1, 7), p(1, 7), p(1, 8)); assert_eq!(at(&h)[0], (1, 5, 1, 10), "a letter in it");
        h.moved_diags("/p/a.go", p(1, 5), p(1, 5), p(1, 6)); assert_eq!(at(&h)[0], (1, 6, 1, 11), "a letter right before it");
        h.moved_diags("/p/a.go", p(2, 0), p(2, 0), p(4, 0)); assert_eq!(at(&h)[1..], [(5, 0, 5, 5), (7, 2, 7, 2)], "two lines above");
        h.moved_diags("/p/a.go", p(4, 0), p(6, 0), p(4, 0)); assert_eq!(at(&h)[1..], [(4, 0, 4, 0), (5, 2, 5, 2)], "its lines deleted");
        assert_eq!(h.moved_diags("/p/b.go", p(0, 0), p(0, 0), p(0, 1)), 0);
    }
    /// (0.18.2) A server that is asked for its problems (it never sent any to Tern before), and problems of an older text.
    #[test]
    fn problems_are_asked_for_and_old_ones_are_not_used() {
        let (bin, _root, a, hub, srv, mut rx) = stand_in("pulls", true); let n = |hub: &Hub, what: &str| hub.file_diags(&a).iter().filter(|d| d.message == what).count();
        srv.sync(&a, "php", "<?php wrong wrong\n"); assert!((0..500).any(|_| { std::thread::sleep(std::time::Duration::from_millis(10)); n(&hub, "wrong") == 2 }), "{:?}", hub.file_diags(&a));
        srv.sync(&a, "php", "<?php wrong\n"); assert!((0..500).any(|_| { std::thread::sleep(std::time::Duration::from_millis(10)); n(&hub, "wrong") == 1 })); assert_eq!(n(&hub, "seen"), 1, "and the ones it sends by itself");
        let v = srv.version_of(&a).unwrap(); let send = |v: i32, m: &str| srv.notify("test/send", json!({"method": "textDocument/publishDiagnostics", "params": {"uri": uri_of(&a), "version": v, "diagnostics": [{"range": {"start": {"line": 0, "character": 0}, "end": {"line": 0, "character": 1}}, "message": m}]}}));
        while let Ok(Some(_)) = rx.try_next() {} send(v - 1, "old"); send(v, "new"); assert!(event(&mut rx, |e| matches!(e, Event::Diagnostics(_, d) if d.iter().any(|d| d.message == "new" || d.message == "old"))).is_some()); assert_eq!((n(&hub, "old"), n(&hub, "new")), (0, 1));
        srv.close(&a); assert!((0..500).any(|_| { std::thread::sleep(std::time::Duration::from_millis(10)); n(&hub, "wrong") == 0 }), "a closed file's go");
        drop(srv); hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// (0.18.2) A repository with a project in a subfolder: its engine works in that folder, one for each such folder, and every
    /// file finds its own; a library's file asks the one that led there. A project that opens starts the engines of its languages.
    #[test]
    fn each_folder_with_a_manifest_has_its_own_engine() {
        let bin = fake::server("folders"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); let root = dir.to_string_lossy().to_string();
        for f in ["api/composer.json", "api/composer.lock", "api/app/a.php", "shop/composer.json", "shop/b.php", "top.php"] { let p = dir.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "<?php\n").unwrap(); }
        let f = |p: &str| format!("{root}/{p}"); let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        hub.open_project(&root, &tx); assert!((0..500).any(|_| { std::thread::sleep(std::time::Duration::from_millis(10)); hub.running(&root).len() == 1 })); assert_eq!(hub.running(&root)[0].0, format!("{root}::api::php"));
        let (a, b, t) = (started(&hub, &root, &f("api/app/a.php"), &tx).unwrap(), started(&hub, &root, &f("shop/b.php"), &tx).unwrap(), started(&hub, &root, &f("top.php"), &tx).unwrap());
        assert_eq!([a.folder.as_str(), b.folder.as_str(), t.folder.as_str()], [f("api"), f("shop"), root.clone()]); assert_eq!(hub.running(&root).len(), 3);
        let roots: Vec<String> = fake::wait(&bin, "all three", |l| l.iter().filter(|m| m["root"].is_string()).count() == 3).iter().filter_map(|m| m["root"].as_str().map(str::to_string)).collect(); for r in ["api", "shop"] { assert!(roots.contains(&f(r)), "{roots:?}"); }
        hub.server(&root, &f("api/app/a.php"), &tx); assert!(Arc::ptr_eq(&hub.server(&root, "/lib/x.php", &tx).unwrap(), &a), "a file outside: the engine asked last");
        assert!(Arc::ptr_eq(&hub.server_of(&f("shop/b.php")).unwrap(), &b) && Arc::ptr_eq(&hub.server_of(&f("api/app/a.php")).unwrap(), &a)); assert_eq!(hub.key_of(&root, "php", &f("shop/b.php")), format!("{root}::shop::php"));
        hub.set_diags(&f("api/app/a.php"), &format!("{root}::api::php"), vec![Default::default()]); assert_eq!((hub.problem_counts(&root), hub.problems(&root).len()), ((1, 0), 1), "its problems are the project's");
        drop((a, b, t)); hub.stop_root(Some(&root)); assert!(hub.running(&root).is_empty() && hub.status.lock().unwrap().is_empty()); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// (0.18.1) A server that ends by itself: who waits for an answer hears it, and so does who asks it later.
    #[test]
    fn who_waits_for_a_server_that_ended_hears_it() {
        let bin = fake::server("ends"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let srv = started(&hub, &root, &a, &tx).expect("started"); srv.sync(&a, "php", "<?php\n");
        // (one it never answers)
        type Look<'a> = &'a mut dyn FnMut() -> Result<Option<Result<Value, String>>, oneshot::Canceled>;
        let heard = |look: Look| { for _ in 0..1000 { match look() { Ok(None) => std::thread::sleep(std::time::Duration::from_millis(5)), r => return r.is_err() } } false };
        let (stx, mut srx) = oneshot::channel(); srv.pending.lock().unwrap().insert(999, stx); srv.notify("test/crash", Value::Null);
        assert!(heard(&mut || srx.try_recv())); assert!(hub.servers.lock().unwrap().is_empty(), "forgotten before it is said");
        for _ in 0..500 { if srv.out.over() { break } std::thread::sleep(std::time::Duration::from_millis(5)); }
        let mut later = srv.request("textDocument/hover", json!({"textDocument": {"uri": uri_of(&a)}})); assert!(heard(&mut || later.try_recv()), "asked later"); srv.notify("x", json!({"y": 1}));
        assert!(srv.pending.lock().unwrap().is_empty() && srv.asked.lock().unwrap().is_empty() && srv.out.list.lock().unwrap().msgs.is_empty());
        let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// (0.18.1) A server behind a script that waits for it, and that hangs: stopping it ends the script only, and its output stays
    /// open. Who waits hears it all the same, and so does who asks later.
    #[test]
    fn who_waits_for_a_stopped_server_behind_a_script_hears_it() {
        let bin = fake::server("wrapped"); let wrap = bin.with_file_name("wrapped-lsp"); let left = bin.with_file_name("pid");
        std::fs::write(&wrap, format!("#!/bin/sh\nsleep 60 &\necho $! > '{}'\nwait\n", left.display())).unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&wrap, std::fs::Permissions::from_mode(0o755)).unwrap();
        let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap(); let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(wrap); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let srv = started(&hub, &root, &a, &tx).expect("started"); let ask = || srv.request("textDocument/hover", json!({"textDocument": {"uri": uri_of(&a)}}));
        let pid = { let mut p = String::new(); for _ in 0..1000 { p = std::fs::read_to_string(&left).unwrap_or_default(); if p.ends_with('\n') { break } std::thread::sleep(std::time::Duration::from_millis(5)); } p.trim().parse::<i32>().expect("it runs") };
        let mut before = ask(); assert!(matches!(before.try_recv(), Ok(None)), "it hangs"); hub.stop_root(Some(&root));
        assert!(before.try_recv().is_err() && ask().try_recv().is_err() && srv.pending.lock().unwrap().is_empty()); assert!(!srv.out.over(), "its output is still open");
        unsafe { libc::kill(pid, libc::SIGKILL); } let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// (0.18.1) A server that takes whole texts and stops reading: what waits for it stays small (the newest text only, but never
    /// past a request someone waits for, a save or a close), and when it grows all the same the server is ended and started again
    /// with the files as they are then.
    #[test]
    fn a_server_that_stops_reading_is_started_again() {
        let bin = fake::server("sync-full-hang"); std::fs::write(bin.with_file_name("sync-full"), "").unwrap();
        // (the first one stops reading after `initialize`; its shell keeps its output open, as a wrapper script does)
        let wrap = bin.with_file_name("hangs-lsp"); let d = bin.parent().unwrap().display();
        std::fs::write(&wrap, format!("#!/bin/sh\nif [ -e '{d}/hung' ]; then exec '{b}'; fi\ntouch '{d}/hung'\n(head -n 2 >/dev/null; printf 'Content-Length: 84\\r\\n\\r\\n{{\"jsonrpc\":\"2.0\",\"id\":1,\"result\":{{\"capabilities\":{{\"textDocumentSync\":{{\"change\":1}}}}}}}}'; exec sleep 30) &\nexec sleep 30\n", b = bin.display())).unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&wrap, std::fs::Permissions::from_mode(0o755)).unwrap();
        let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap();
        let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(wrap); hub.test_most.store(3 << 20, Ordering::Relaxed);
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        let mut running = || { for _ in 0..500 { while let Ok(Some(e)) = rx.try_next() { if let Event::Status(_, _, Status::Running) = e { return true } } std::thread::sleep(std::time::Duration::from_millis(10)); } false };
        let srv = started(&hub, &root, &a, &tx).expect("started"); assert!(running()); assert!(!srv.incremental());
        let mut t = format!("<?php\n{}", "// filler line\n".repeat(70_000)); srv.sync(&a, "php", &t);
        let mut key = |srv: &Server| { t.insert(6, 'x'); srv.sync(&a, "php", &t); t.clone() }; let waits = |srv: &Server| { let q = srv.out.list.lock().unwrap(); (q.msgs.iter().filter(|m| m.0["method"] == "textDocument/didChange").count(), q.bytes) };
        // 30 keys of a 1 MB file, each asking for completions that nobody waits for any more at the next one
        for _ in 0..30 { key(&srv); drop(srv.request("textDocument/completion", json!({"textDocument": {"uri": uri_of(&a)}}))); }
        let (n, bytes) = waits(&srv); assert!(n == 1 && bytes < 2 << 20, "{n} texts, {bytes} bytes wait");
        // a request someone waits for and a save keep the text of their moment
        let asked = srv.request("textDocument/hover", json!({"textDocument": {"uri": uri_of(&a)}})); key(&srv); assert_eq!(waits(&srv).0, 2); key(&srv); assert_eq!(waits(&srv).0, 2);
        srv.saved(&a); let last = key(&srv);
        for _ in 0..300 { if hub.servers.lock().unwrap().is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
        assert!(hub.servers.lock().unwrap().is_empty(), "it is ended"); assert_eq!(waits(&srv), (0, 0), "nothing of it is kept"); assert!(futures::executor::block_on(asked).is_err(), "who asked hears it"); drop(srv);
        let again = started(&hub, &root, &a, &tx).expect("started again"); assert!(running()); again.sync(&a, "php", &last);
        let l = fake::wait(&bin, "the file", |l| l.iter().any(|m| m["m"] == "textDocument/didOpen")); assert_eq!(l.iter().find(|m| m["m"] == "textDocument/didOpen").unwrap()["text"].as_str(), Some(last.as_str()), "with the newest text");
        // (the end of the first one is taken in once: the new one is not taken for ended)
        std::thread::sleep(std::time::Duration::from_millis(300)); assert_eq!(hub.running(&root).len(), 1); assert!(!running_ended(&hub, &root));
        hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    fn running_ended(hub: &Hub, root: &str) -> bool { hub.crashes.lock().unwrap().iter().any(|(k, v)| k.starts_with(root) && v.len() != 1) }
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
        crate::core::lsp_recipes::set_in_use(&root, "php", Some("phpantom")); assert!(hub.extras(&root, &a, &tx).is_empty(), "PHPantom answers for Laravel itself");
        crate::core::lsp_recipes::set_in_use(&root, "php", Some("intelephense"));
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
    /// 0.9.1: an edit reaches the server as the range that changed (not the whole file every time), counted the way
    /// servers count (UTF-16 columns, `\r\n` one line break); applying it to the old text gives the new one.
    #[test]
    fn an_edit_is_the_range_that_changed() {
        let apply = |old: &str, c: &Value| -> String {
            let line_start = |t: &str, l: u64| -> usize { let mut n = 0; let mut i = 0; let b = t.as_bytes(); while n < l && i < b.len() { if b[i] == b'\n' { n += 1; } else if b[i] == b'\r' && b.get(i + 1) != Some(&b'\n') { n += 1; } i += 1; } i };
            let off = |t: &str, p: &Value| { let s = line_start(t, p["line"].as_u64().unwrap()); let mut u = 0u64; let mut o = s; for ch in t[s..].chars() { if u >= p["character"].as_u64().unwrap() || ch == '\n' || ch == '\r' { break } u += ch.len_utf16() as u64; o += ch.len_utf8(); } o };
            let (a, b) = (off(old, &c["range"]["start"]), off(old, &c["range"]["end"]));
            format!("{}{}{}", &old[..a], c["text"].as_str().unwrap(), &old[b..])
        };
        for (old, new) in [("abc\ndef\n", "abc\ndXef\n"), ("hello", "hello world"), ("a😀b\nc", "a😀Xb\nc"), ("one\r\ntwo\r\n", "one\r\nTWO\r\n"), ("x\r\ny", "x\ny"), ("x\ny", "x\r\ny"), ("aaaa", "aa"), ("", "new"), ("gone", ""), ("üü", "üöü"), ("l1\nl2\nl3\n", "l1\nl3\n")] {
            let c = text_change(old, new).unwrap_or_else(|| panic!("{old:?}"));
            assert_eq!(apply(old, &c), new, "{old:?} → {new:?}: {c}");
        }
        assert!(text_change("same", "same").is_none());
        let c = text_change("<?php\n$a = 1;\n", "<?php\n$ab = 1;\n").unwrap();
        assert_eq!((c["range"]["start"]["line"].as_u64(), c["range"]["start"]["character"].as_u64(), c["text"].as_str()), (Some(1), Some(2), Some("b")), "one letter: {c}");
        let c = text_change("😀a", "😀ba").unwrap();
        assert_eq!(c["range"]["start"]["character"], 2, "an emoji is 2 UTF-16 units");
    }
    /// 0.9.1: a server that takes ranges gets only what changed, in order; one that takes only whole texts (Full)
    /// keeps getting the whole text. Its copy stays the editor's text either way.
    #[test]
    fn servers_get_ranges_when_they_take_them() {
        for full in [false, true] {
            let bin = fake::server(if full { "sync-full" } else { "sync-inc" });
            if full { std::fs::write(bin.with_file_name("sync-full"), "").unwrap(); }
            let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap();
            let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
            let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone());
            let (tx, mut rx) = futures::channel::mpsc::unbounded();
            let srv = started(&hub, &root, &a, &tx).expect("started");
            for _ in 0..300 { if !srv.caps.lock().unwrap().is_null() { break } std::thread::sleep(std::time::Duration::from_millis(10)); }
            while let Ok(Some(_)) = rx.try_next() {}
            assert_eq!(srv.incremental(), !full);
            let mut text = String::from("<?php\nfunction greet() {}\n");
            text.push_str(&"// filler line\n".repeat(200));
            srv.sync(&a, "php", &text);
            // typing: a letter at a time, a paste, a deleted line
            let mut t = text.clone();
            for (i, ch) in "abc".chars().enumerate() { t.insert(6 + i, ch); srv.sync(&a, "php", &t); }
            t = t.replacen("greet", "greet_all", 1); srv.sync(&a, "php", &t);
            t = t.replacen("// filler line\n", "", 1); srv.sync(&a, "php", &t);
            let l = fake::wait(&bin, "the last edit", |l| l.iter().any(|m| m["m"] == "applied" && m["version"] == 6));
            let applied: Vec<&Value> = l.iter().filter(|m| m["m"] == "applied").collect();
            assert_eq!(applied.last().unwrap()["doc"].as_str(), Some(t.as_str()), "the server's copy is the editor's text");
            // (0.18.1) a whole text takes the place of an older one still waiting: versions may be left out, never turned around
            let got: Vec<i64> = applied.iter().map(|m| m["version"].as_i64().unwrap()).collect(); assert!(got.is_sorted_by(|a, b| a < b) && (full || got == [2, 3, 4, 5, 6]), "in order: {got:?}");
            if full { assert!(applied.iter().all(|m| m["ranged"] == false && m["sent"].as_u64().unwrap() > 3000), "Full: the whole text every time"); }
            else { assert!(applied.iter().all(|m| m["ranged"] == true && m["sent"].as_u64().unwrap() < 10), "only the edit: {applied:?}"); }
            hub.stop_root(None);
            let _ = std::fs::remove_dir_all(bin.parent().unwrap());
        }
    }
    /// 0.9.1: Cancel stops a helper's set-up at once (also when another project waits for it), the language says
    /// "not installed" again, nothing half-installed counts, and it is not set up again by itself (Install does).
    #[test]
    fn cancel_stops_a_setup_and_it_is_not_started_again_by_itself() {
        let d = std::env::temp_dir().join(format!("tern-lsp-cancel-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, servers, proj) = (d.join("bin"), d.join("servers"), d.join("proj"));
        for x in [&bin, &servers, &proj] { std::fs::create_dir_all(x).unwrap(); }
        use std::os::unix::fs::PermissionsExt;
        // a slow npm that would make the program at the very end
        for (n, body) in [("node", "echo v20.0.0"), ("npm", "mkdir -p \"$3/node_modules/.bin\"; echo started > \"$3/npm-started\"; sleep 8; printf '#!/bin/sh\\n' > \"$3/node_modules/.bin/yaml-language-server\"; chmod +x \"$3/node_modules/.bin/yaml-language-server\"")] { let p = bin.join(n); std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        let root = std::fs::canonicalize(&proj).unwrap().to_string_lossy().to_string(); let f = format!("{root}/a.yaml");
        let hub = Arc::new(Hub::default()); hub.auto_install.store(true, Ordering::Relaxed);
        *hub.test_install.lock().unwrap() = Some((servers.clone(), path_env));
        let (tx, mut rx) = futures::channel::mpsc::unbounded();
        assert!(hub.server(&root, &f, &tx).is_none());
        let key = format!("{root}::yaml");
        let state = |h: &Hub| h.status.lock().unwrap().get(&key).map(|x| x.1.clone());
        // (0.18.2) opening a file sets nothing up (this one comes in the background, `installs::bring_general`): it says what is missing
        for _ in 0..300 { if matches!(state(&hub), Some(Status::Missing(_))) { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert!(matches!(state(&hub), Some(Status::Missing(_))) && !servers.join("npm-started").exists(), "not by opening a file: {:?}", state(&hub));
        // while it comes, the next file of the language waits for it
        crate::core::lsp_recipes::install_start_in("yaml", servers.clone(), hub.test_install.lock().unwrap().clone().unwrap().1).unwrap();
        hub.since.lock().unwrap().insert(key.clone(), std::time::Instant::now() - MISSING_RETRY);
        assert!(hub.server(&root, &f, &tx).is_none());
        for _ in 0..300 { if servers.join("npm-started").exists() && matches!(state(&hub), Some(Status::Installing(_))) { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert!(matches!(state(&hub), Some(Status::Installing(_))), "{:?}", state(&hub));
        let t0 = std::time::Instant::now();
        hub.cancel_install(&root, "yaml");
        for _ in 0..300 { if matches!(state(&hub), Some(Status::Missing(_))) { break } std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert!(matches!(state(&hub), Some(Status::Missing(_))), "not installed again: {:?}", state(&hub));
        assert!(t0.elapsed() < std::time::Duration::from_secs(5), "stopped at once, not after npm ended ({:?})", t0.elapsed());
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!servers.join("node_modules/.bin/yaml-language-server").exists(), "the stopped npm made nothing");
        assert!(crate::core::lsp_recipes::find_with("yaml", &root, "", &servers, "/usr/bin:/bin").is_err(), "nothing counts as installed");
        // not again by itself: the next file of the language (after the wait for a missing one) does not start it
        hub.since.lock().unwrap().insert(key.clone(), std::time::Instant::now() - MISSING_RETRY);
        while let Ok(Some(_)) = rx.try_next() {}
        assert!(hub.server(&root, &f, &tx).is_none());
        std::thread::sleep(std::time::Duration::from_millis(400));
        assert!(!matches!(state(&hub), Some(Status::Installing(_))), "not set up again by itself");
        assert!(!hub.cancelled.lock().unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod changed {
    use super::*;
    use super::tests::started;
    fn exe(p: &std::path::Path, t: &str) { use std::os::unix::fs::PermissionsExt; std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o755)).unwrap(); }
    fn starts(dir: &std::path::Path) -> usize { std::fs::read_to_string(dir.join("log")).unwrap_or_default().lines().filter(|l| l.contains("\"m\": \"initialize\"")).count() }
    fn until(what: &str, f: impl Fn() -> bool) { let t0 = std::time::Instant::now(); while !f() { assert!(t0.elapsed().as_secs() < 20, "{what}"); std::thread::sleep(std::time::Duration::from_millis(20)); } }
    /// (0.18.2) Settings' Update puts another program in the engine's place: it runs from then on, in every project of that machine, not
    /// after a restart. What was set up beside it leaves the others alone. ty that comes while Pyrefly runs starts too.
    #[test]
    fn an_updated_engine_is_used_at_once() {
        let d = std::env::temp_dir().join(format!("tern-lsp-updated-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let servers = d.join("servers"); let bin = servers.join("node_modules/.bin"); exe(&bin.join("yaml-language-server"), fake::SCRIPT); exe(&bin.join("bash-language-server"), "#!/bin/sh\n");
        let root = |n: &str| { let p = d.join(n); std::fs::create_dir_all(&p).unwrap(); std::fs::canonicalize(&p).unwrap().to_string_lossy().to_string() }; let (a, b, py) = (root("a"), root("b"), root("py")); for r in [&a, &b] { std::fs::write(format!("{r}/x.yaml"), "a: 1\n").unwrap(); } std::fs::write(format!("{py}/x.py"), "a = 1\n").unwrap();
        let hub = Arc::new(Hub::default()); *hub.test_install.lock().unwrap() = Some((servers.clone(), "/usr/bin:/bin".into())); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let one = started(&hub, &a, &format!("{a}/x.yaml"), &tx).unwrap(); let two = started(&hub, &b, &format!("{b}/x.yaml"), &tx).unwrap(); until("both run", || starts(&bin) == 2);
        hub.tools_changed(&a, &["bash-ls"], &tx); std::thread::sleep(std::time::Duration::from_millis(700)); assert_eq!(starts(&bin), 2, "nothing of theirs changed");
        hub.tools_changed(&a, &["yaml-ls"], &tx); until("both run the new one", || starts(&bin) == 4); assert!(one.stopping.load(Ordering::Relaxed) && two.stopping.load(Ordering::Relaxed));
        // ty next to Pyrefly
        let put = |id: &str| { let r = crate::core::lsp_recipes::recipe_id(id).unwrap(); let f = servers.join(crate::core::lsp_recipes::own_folder(r)); let crate::core::lsp_recipes::Install::Download(l) = r.install else { panic!() }; let me = crate::core::lsp_recipes::system(); let x = l.iter().find(|x| (x.os, x.arch) == me).unwrap(); exe(&f.join(x.bin), fake::SCRIPT); std::fs::write(f.join(crate::core::lsp_recipes::COMPLETE), "").unwrap(); f.join(x.bin).parent().unwrap().to_path_buf() };
        put("pyrefly"); started(&hub, &py, &format!("{py}/x.py"), &tx).unwrap(); let runs = |g: &str| hub.running(&py).iter().any(|(k, _)| k.ends_with(&format!("::{g}"))); until("Pyrefly", || runs("py")); assert!(!runs("ty"));
        let ty = put("ty"); hub.tools_changed(&py, &["ty"], &tx); until("ty runs next to it", || runs("ty")); assert!(runs("py")); until("it is asked", || starts(&ty) == 1);
        hub.stop_root(None); let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.18.2) Many asked for an engine at the same moment: one is started. Stopped and started again while it was looked for: one too.
    #[test]
    fn one_start_of_an_engine_at_a_time() {
        for closed in [false, true] {
            let bin = fake::server(&format!("once-{closed}")); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap(); let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, _rx) = futures::channel::mpsc::unbounded(); let n = 8;
            // (the programs that run, by their name in the list of all)
            let name = format!("{}/fake-lsp", bin.parent().unwrap().file_name().unwrap().to_string_lossy()); let alive = || String::from_utf8_lossy(&Command::new("/bin/ps").args(["-Ao", "command"]).output().unwrap().stdout).lines().filter(|l| l.contains(&name)).count();
            for i in 0..n { let r = dir.join(format!("p{i}")); std::fs::create_dir_all(&r).unwrap(); let (root, bar) = (r.to_string_lossy().to_string(), std::sync::Barrier::new(16));
                std::thread::scope(|s| for k in 0..16 { let (hub, root, bar, tx) = (&hub, &root, &bar, &tx); s.spawn(move || { bar.wait(); if closed && k == 0 { std::thread::sleep(std::time::Duration::from_micros(i as u64 * 1500)); hub.stop_root(Some(root)); } hub.server(root, &format!("{root}/a.php"), tx); }); }); started(&hub, &root, &format!("{root}/a.php"), &tx).unwrap(); }
            until("all run", || starts(&dir) >= n); std::thread::sleep(std::time::Duration::from_millis(900));
            // (one that ran already when its project was closed is ended, and another started: that one runs alone)
            if !closed { assert_eq!(starts(&dir), n, "engines started for {n} projects"); } until("one runs for each project", || alive() == n);
            hub.stop_root(None); until("none after they are closed", || alive() == 0); let _ = std::fs::remove_dir_all(&dir);
        }
    }
    /// (0.18.2) A project closed in the moment its engine is started: none is left, and the one started after that is the only one.
    #[test]
    fn a_project_closed_during_a_start_leaves_no_engine() {
        let bin = fake::server("left"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap(); let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); hub.test_pause.store(700, Ordering::Relaxed); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let (root, file) = (dir.to_string_lossy().to_string(), format!("{}/a.php", dir.display())); let name = format!("{}/fake-lsp", bin.parent().unwrap().file_name().unwrap().to_string_lossy()); let alive = || String::from_utf8_lossy(&Command::new("/bin/ps").args(["-Ao", "stat,command"]).output().unwrap().stdout).lines().filter(|l| l.contains(&name) && !l.starts_with('Z')).count();
        hub.server(&root, &file, &tx); until("it is started", || alive() == 1); hub.stop_root(Some(&root)); std::thread::sleep(std::time::Duration::from_millis(1200)); assert!(hub.servers.lock().unwrap().is_empty() && alive() == 0, "closed: none");
        hub.server(&root, &file, &tx); until("started again", || alive() == 1); hub.stop_root(Some(&root)); hub.test_pause.store(0, Ordering::Relaxed); let now = started(&hub, &root, &file, &tx).unwrap(); std::thread::sleep(std::time::Duration::from_millis(1200));
        assert!(hub.server(&root, &file, &tx).is_some_and(|s| Arc::ptr_eq(&s, &now)) && alive() == 1, "the newer one, alone"); drop(now); hub.stop_root(None);
        // (an ended program that nobody asked about stays in the system's list as long as Tern runs)
        let me = std::process::id().to_string(); until("no ended one is left in the list", || !String::from_utf8_lossy(&Command::new("/bin/ps").args(["-Ao", "ppid,stat"]).output().unwrap().stdout).lines().any(|l| { let mut w = l.split_whitespace(); w.next() == Some(&me) && w.next().is_some_and(|s| s.starts_with('Z')) })); let _ = std::fs::remove_dir_all(&dir);
    }
    /// (0.18.2) A project closed while its helper is set up gets no engine when it is done.
    #[test]
    fn a_project_closed_during_a_setup_gets_no_engine() {
        let d = std::env::temp_dir().join(format!("tern-lsp-closed-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); let (bin, servers, proj) = (d.join("bin"), d.join("servers"), d.join("proj")); std::fs::create_dir_all(&proj).unwrap();
        exe(&bin.join("node"), "#!/bin/sh\necho v20.0.0\n"); exe(&d.join("script"), fake::SCRIPT); exe(&bin.join("npm"), &format!("#!/bin/sh\n[ $1 = install ] || exit 0\nmkdir -p \"$3/node_modules/.bin\"; sleep 1; cp '{}' \"$3/node_modules/.bin/yaml-language-server\"\n", d.join("script").display()));
        crate::core::installs::allow(&["yaml-ls"]).unwrap(); let root = std::fs::canonicalize(&proj).unwrap().to_string_lossy().to_string(); let key = format!("{root}::yaml"); let hub = Arc::new(Hub::default()); *hub.test_install.lock().unwrap() = Some((servers.clone(), format!("{}:/usr/bin:/bin", bin.display()))); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let state = || hub.status.lock().unwrap().get(&key).map(|x| x.1.clone()); hub.install_now(&root, Lang { lang: "yaml", lang_id: "", group: "yaml", label: "YAML language server" }, &tx); until("set up", || matches!(state(), Some(Status::Installing(_))));
        hub.stop_root(Some(&root)); std::thread::sleep(std::time::Duration::from_millis(2500)); assert_eq!((hub.running(&root).len(), state()), (0, None)); assert_eq!(starts(&servers.join("node_modules/.bin")), 0);
        let _ = std::fs::remove_dir_all(&d);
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
        if super::super::lsp_recipes::find("py", &r, "").is_err() { eprintln!("pyright not installed here"); return }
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
