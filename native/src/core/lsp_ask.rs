//! (0.18.2) One way to ask where something is: ⌘-click, ⌘B, Peek, usages, implementations and types all go through `Ask`, so they ask
//! the same engines and say the same. Which engine of a language answers what is decided here, once (`better`).
use super::lsp::{self, Answer, Event, Hub, Reading, Server, Soon, Text};
use super::lsp_files;
use serde_json::{json, Value};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What { Definition, Type, Implementation, Usages }
impl What {
    pub fn method(self) -> &'static str { match self { What::Definition => "textDocument/definition", What::Type => "textDocument/typeDefinition", What::Implementation => "textDocument/implementation", What::Usages => "textDocument/references" } }
    fn cap(self) -> &'static str { match self { What::Definition => "definitionProvider", What::Type => "typeDefinitionProvider", What::Implementation => "implementationProvider", What::Usages => "referencesProvider" } }
}
/// A place: file, line (0-based), column (UTF-16 units, as engines count).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place { pub path: String, pub line: u32, pub col: u32 }
/// Who found the places: an engine (or Tern's exact reading of an import or a class map), or only the same name somewhere (no
/// engine knew: said to the person, never shown as the answer).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By { Engine, Exact, Name }
#[derive(Clone, Debug, PartialEq)]
pub enum Found {
    /// `part`: the engine still reads the project, there may be more
    Places { list: Vec<Place>, by: By, part: bool },
    /// nothing yet: the engine still reads the project ("Reading project… 38 %")
    Reading(String),
    Nothing,
}

/// The engine of a language that answers this better than its main one (measured on 86 questions in three projects: usages,
/// implementations, renames and callers of Python are right more often with ty, everything else with Pyrefly).
pub fn better(group: &str, method: &str) -> Option<&'static str> {
    (group == "py" && matches!(method, "textDocument/references" | "textDocument/implementation" | "textDocument/rename" | "textDocument/prepareRename" | "textDocument/prepareCallHierarchy")).then_some("ty")
}
/// Whether an engine that works next to a file's own is asked this at all: ty only what it answers better and where something is,
/// so suggestions, quick fixes and formatting are not there twice (nor worked out twice at every key).
pub fn helps(group: &str, method: &str) -> bool { group != "ty" || better("py", method) == Some("ty") || matches!(method, "textDocument/definition" | "textDocument/typeDefinition") }
/// While an engine still reads the project, its answer is waited for this long.
const PATIENCE: Duration = Duration::from_millis(1500);
pub fn places_of(v: &Value) -> Vec<Place> {
    let one = [v.clone()]; let list: &[Value] = match v { Value::Array(a) => a, Value::Object(_) => &one, _ => &[] };
    let mut out: Vec<Place> = vec![]; let mut seen = std::collections::HashSet::new();
    // (`new Basket()`: some engines give the class and its constructor. The one inside the other is where to go, not a choice)
    let span = |l: &Value| Some((l["targetUri"].as_str()?.to_string(), lsp_at(&l["targetRange"]["start"])?, lsp_at(&l["targetRange"]["end"])?)); let spans: Vec<_> = if list.len() > 1 && list.len() <= 8 { list.iter().filter_map(span).collect() } else { vec![] };
    let holds = |l: &Value| span(l).is_some_and(|(u, a, b)| spans.iter().any(|(v, c, d)| *v == u && a <= *c && *d <= b && (a, b) != (*c, *d)));
    for l in list.iter().filter(|l| spans.len() < 2 || !holds(l)) { let Some(uri) = l["uri"].as_str().or(l["targetUri"].as_str()) else { continue }; let r = if l["targetSelectionRange"].is_object() { &l["targetSelectionRange"] } else { &l["range"] };
        let Some(line) = r["start"]["line"].as_u64() else { continue }; let p = Place { path: lsp::path_of(uri), line: line as u32, col: r["start"]["character"].as_u64().unwrap_or(0) as u32 }; if seen.insert(p.clone()) { out.push(p); } }
    out
}
fn lsp_at(p: &Value) -> Option<(u64, u64)> { Some((p["line"].as_u64()?, p["character"].as_u64()?)) }
fn after(d: Duration) -> futures::channel::oneshot::Receiver<()> { let (tx, rx) = futures::channel::oneshot::channel(); std::thread::spawn(move || { std::thread::sleep(d); let _ = tx.send(()); }); rx }

/// A symbol of the project by its name (Search Everywhere).
#[derive(Clone, Debug, PartialEq)]
pub struct Symbol { pub name: String, pub kind: u64, pub inside: String, pub at: Place }
/// At most this many of one engine.
const SYMBOLS: usize = 200;
/// The project's symbols that match, as its running engines find them, each once (two engines of Python find different ones: Pyrefly
/// also by capital letters, "PagPerTes"). None is started for it. Waits.
pub async fn symbols(hub: &Hub, root: &str, query: &str) -> Vec<Symbol> {
    // (all asked at the same time)
    let all: Vec<Answer> = hub.running(root).into_iter().filter(|(_, s)| s.reading() != Reading::Starting && s.can("workspaceSymbolProvider")).map(|(_, s)| s.request("workspace/symbol", json!({"query": query}))).collect();
    let mut out: Vec<Symbol> = vec![]; let mut seen = std::collections::HashSet::new();
    for r in futures::future::join_all(all).await { let Ok(Ok(v)) = r else { continue };
        for x in v.as_array().into_iter().flatten().take(SYMBOLS) { let (Some(name), Some(at)) = (x["name"].as_str(), places_of(&json!([{"uri": x["location"]["uri"], "range": x["location"]["range"].as_object().map_or(json!({"start": {"line": 0, "character": 0}}), |r| json!(r))}])).pop()) else { continue };
            if seen.insert((at.path.clone(), at.line, name.to_string())) { out.push(Symbol { name: name.into(), kind: x["kind"].as_u64().unwrap_or(0), inside: x["containerName"].as_str().unwrap_or("").into(), at }); } } }
    out
}

/// A question about a place of a file: made on the window's thread (engines that do not run yet are started, nothing is waited
/// for), asked off it.
pub struct Ask { root: String, path: String, lang_id: &'static str, soon: Vec<Soon>, what: What, any: bool, /** the other machine did not say yet which engines there are besides */ more: Option<(Arc<Hub>, futures::channel::mpsc::UnboundedSender<Event>)> }
impl Ask {
    pub fn new(hub: &Arc<Hub>, root: &str, path: &str, what: What, tx: &futures::channel::mpsc::UnboundedSender<Event>) -> Self {
        let info = lsp::lang_info(path); let mut soon: Vec<Soon> = vec![]; let mut any = false;
        if let Some(i) = info {
            let main = hub.server_soon(root, path, tx); let more = hub.extras_soon(root, path, tx); let first = better(i.group, what.method()); any = main.is_some();
            // the better one first, then the main one, then the others (Laravel's: a view's name to its Blade file)
            let (a, b): (Vec<_>, Vec<_>) = more.into_iter().partition(|(g, _)| Some(*g) == first);
            soon.extend(a.into_iter().map(|x| x.1)); soon.extend(main); soon.extend(b.into_iter().map(|x| x.1));
        }
        Self { root: root.into(), path: path.into(), lang_id: info.map_or("", |i| i.lang_id), soon, what, any, more: (what == What::Usages && !hub.extras_known(root, path)).then(|| (hub.clone(), tx.clone())) }
    }
    /// `line`, `col`: 0-based, UTF-16; `word`: the name there ("": none). Waits (off the window's thread).
    pub async fn places(mut self, text: &Text, line: u32, col: u32, word: &str) -> Result<Found, String> {
        if let Some((hub, tx)) = self.more.take() { hub.know_extras(&self.root, &self.path).await; self.soon.extend(hub.extras_soon(&self.root, &self.path, &tx).into_iter().map(|x| x.1)); }
        let mut p = json!({"textDocument": {"uri": lsp::uri_of(&self.path)}, "position": {"line": line, "character": col}}); if self.what == What::Usages { p["context"] = json!({"includeDeclaration": true}); }
        let mut reading: Option<String> = None; let mut err = None; let mut knew = false;
        // (usages: every engine's together. Each of Python's two misses some: ty those through Django's managers, Pyrefly others; a
        // usage that is not told is a rename that breaks the code)
        let mut all: Vec<Place> = vec![]; let mut had = std::collections::HashSet::new();
        for s in self.soon {
            let Some(s) = s.get().await else { continue };
            // (one that did not say yet what it can: asked, it answers when it runs)
            if s.reading() != Reading::Starting && !s.can(self.what.cap()) { continue }
            if !s.sync(&self.path, self.lang_id, text) { return Err(lsp::STALE_ASK.into()) }
            knew = true;
            let was = s.reading(); let (mut r, mut words) = answer(&s, s.request(self.what.method(), p.clone())).await;
            // (it had read all only while it answered: what it said may be the half of it)
            if self.what == What::Usages && was != Reading::Ready && words.is_none() && !s.over() { (r, words) = answer(&s, s.request(self.what.method(), p.clone())).await; }
            if let Some(w) = words { reading.get_or_insert(w); }
            match r { Some(Ok(v)) => { let list = places_of(&v); if self.what == What::Usages { all.extend(list.into_iter().filter(|p| had.insert(p.clone()))); } else if !list.is_empty() { return Ok(Found::Places { list: lsp_files::in_code(&self.root, list), by: By::Engine, part: false }) } } Some(Err(e)) => { err.get_or_insert(e); } None => {} }
        }
        if !all.is_empty() { return Ok(Found::Places { list: all, by: By::Engine, part: reading.is_some() }) }
        let of = |d: Vec<lsp_files::Def>| -> Vec<Place> { d.into_iter().map(|d| Place { path: d.path, line: d.line.saturating_sub(1) as u32, col: 0 }).collect() };
        match self.what {
            What::Definition => {
                let list = of(lsp_files::exact_at(&self.root, &self.path, text, line, col)); if !list.is_empty() { return Ok(Found::Places { list, by: By::Exact, part: false }) }
                if let Some(w) = reading { return Ok(Found::Reading(w)) } if let Some(e) = err { return Err(e) }
                let list = if word.is_empty() { vec![] } else { of(lsp_files::definitions(&self.root, word)) };
                Ok(if list.is_empty() { Found::Nothing } else { Found::Places { list, by: By::Name, part: false } })
            }
            What::Usages => {
                if let Some(w) = reading { return Ok(Found::Reading(w)) } if let Some(e) = err { return Err(e) }
                let list: Vec<Place> = if word.is_empty() { vec![] } else { lsp_files::text_usages(&self.root, word, 1000)?.into_iter().map(|h| Place { path: h.path, line: h.line.saturating_sub(1), col: h.col }).collect() };
                Ok(if list.is_empty() { Found::Nothing } else { Found::Places { list, by: By::Name, part: false } })
            }
            // only an engine knows these
            _ => match (reading, err) { (Some(w), _) => Ok(Found::Reading(w)), (_, Some(e)) => Err(e), _ if !knew => Err(if self.any { "The language helper does not know this".into() } else { "No language helper runs for this file".into() }), _ => Ok(Found::Nothing) },
        }
    }
}
/// The texts of the open editors, of one moment.
pub type Open = std::collections::HashMap<String, Text>;
/// The text of a file: an open editor's, else as saved where it is. Waits.
pub fn text_of(path: &str, open: &Open) -> Option<Text> {
    if let Some(t) = open.get(path) { return Some(t.clone()) }
    if super::remote::is_remote(path) { return super::remote::call(path, "read", json!({"path": path})).ok().and_then(|v| v.as_str().map(|s| Text::new(s.to_string()))) }
    std::fs::metadata(path).ok().filter(|m| m.len() < 4 << 20)?; std::fs::read_to_string(path).ok().map(Text::new)
}
/// How many types Go to Super looks at, and how far up.
const SUPERS: (usize, usize) = (60, 10);
/// Go to Super: from a method, the ones it overrides or implements (the nearest type up that has it, on each branch); from a type,
/// what it is made of. The names of a type's head are asked for one by one, as a click on them would, so it works with every
/// engine that finds definitions. `hub`: engines that do not run yet are started. Waits.
pub async fn over(hub: &Arc<Hub>, root: &str, path: &str, line: u32, tx: &futures::channel::mpsc::UnboundedSender<Event>, open: &Open) -> Result<Found, String> {
    use super::codeacts::{method_of, supers};
    let Some(text) = text_of(path, open) else { return Ok(Found::Nothing) };
    let Some((head, method)) = method_of(path, &text, &super::outline::outline(path, &text), line) else { return Ok(Found::Nothing) };
    let mut look: std::collections::VecDeque<(String, Text, u32, usize)> = [(path.to_string(), text, head, 0usize)].into(); let mut out: Vec<Place> = vec![]; let mut by = By::Exact; let mut seen = std::collections::HashSet::new(); let mut n = 0;
    while let Some((p, t, head, deep)) = look.pop_front() {
        let mut names = supers(&p, &t, head); if super::symscan::ext_of(&p) == "rs" && t.lines().nth(head as usize).is_some_and(|l| l.contains("impl")) { names.truncate(1); }
        for (l, byte, name) in names {
            n += 1; if n > SUPERS.0 { break }
            let col = t.lines().nth(l as usize).map_or(0, |x| x[..byte.min(x.len())].encode_utf16().count() as u32);
            let known = open.contains_key(&p); let r = Ask::new(hub, root, &p, What::Definition, tx).places(&t, l, col, &name).await;
            if !known { hub.closed(&p); }
            let (list, how) = match r? { Found::Places { list, by, .. } => (list, by), f @ Found::Reading(_) => return Ok(f), Found::Nothing => continue };
            // (only the same name: when it is the one there is)
            if how == By::Name { if list.len() > 1 { continue } by = By::Name; }
            for d in list { if !seen.insert(d.clone()) { continue }
                let Some(m) = &method else { out.push(d); continue };
                let Some(t2) = text_of(&d.path, open) else { continue }; let items = super::outline::outline(&d.path, &t2);
                let Some(ty) = items.iter().find(|i| i.line == d.line + 1).or_else(|| items.iter().find(|i| i.name == name)) else { continue };
                match items.iter().find(|i| i.name == *m && i.line > ty.line && i.line <= ty.end && i.depth == ty.depth + 1) {
                    Some(i) => { let col = t2.lines().nth(i.line as usize - 1).and_then(|x| x.find(m.as_str()).map(|b| x[..b].encode_utf16().count() as u32)).unwrap_or(0); out.push(Place { path: d.path, line: i.line - 1, col }); }
                    None => if deep < SUPERS.1 { let head = ty.line - 1; look.push_back((d.path, t2, head, deep + 1)); } }
            }
        }
    }
    let mut once = std::collections::HashSet::new(); out.retain(|p| once.insert(p.clone()));
    Ok(if out.is_empty() { Found::Nothing } else { Found::Places { list: out, by, part: false } })
}
/// The answer, and what to say when the engine still reads the project (it is waited for a moment only then: some answer nothing
/// until all is read).
async fn answer(s: &Server, a: Answer) -> (Option<Result<Value, String>>, Option<String>) {
    let words = |s: &Server| match s.reading() { Reading::Project { .. } => s.reading().words(), _ => None };
    let gone = |r: Result<Result<Value, String>, _>| r.unwrap_or_else(|_: futures::channel::oneshot::Canceled| Err("The language helper stopped".into()));
    if words(s).is_none() { return (Some(gone(a.await)), words(s)) }
    match futures::future::select(a, after(PATIENCE)).await { futures::future::Either::Left((r, _)) => (Some(gone(r)), words(s)), futures::future::Either::Right((_, a)) => { let w = words(s); if w.is_none() { return (Some(gone(a.await)), None) } (None, w) } }
}
/// Two engines' edits for one rename: the first's, and what the second changes besides (the same place once; one that overlaps: the first's).
pub fn both_edits(a: Value, b: Value) -> Value {
    let plan = super::lsp_edit::plan(&a); if plan.is_empty() { return b } let mut a = a; let mut more = vec![];
    for (p, edits) in super::lsp_edit::plan(&b).texts {
        let have: Vec<_> = plan.texts.iter().filter(|x| x.0 == p).flat_map(|x| x.1.iter().map(|e| (e.range.start, e.range.end))).collect();
        let new: Vec<Value> = edits.into_iter().filter(|e| have.iter().all(|(s, t)| e.range.end <= *s && e.range.start < *s || e.range.start >= *t && e.range.end > *t)).map(|e| json!(e)).collect();
        if !new.is_empty() { more.push(json!({"textDocument": {"uri": lsp::uri_of(&p), "version": null}, "edits": new})); }
    }
    if more.is_empty() { return a }
    if let Some(o) = a.as_object_mut() { let mut dc: Vec<Value> = o.remove("changes").and_then(|c| c.as_object().cloned()).into_iter().flatten().map(|(u, e)| json!({"textDocument": {"uri": u, "version": null}, "edits": e})).collect();
        // (before what it does with files: an edit names a file as it is called at its place in the list)
        dc.extend(more); dc.extend(o.remove("documentChanges").and_then(|d| d.as_array().cloned()).unwrap_or_default()); o.insert("documentChanges".into(), json!(dc)); }
    a
}
/// How long a rename waits for an engine that still starts or reads the project.
#[cfg(not(test))] const READS: Duration = Duration::from_secs(60);
#[cfg(test)] const READS: Duration = Duration::from_secs(2);
/// An engine's answer when it has read the project: before, one may answer with the files it has so far. `Err`: there is none, and a rename
/// without it would be half of one.
async fn whole(s: Arc<Server>, method: &str, path: &str, p: Value) -> Result<Result<Value, String>, String> {
    let (at, end) = (s.version_of(path), std::time::Instant::now() + READS);
    loop {
        while let Some(w) = s.reading().words() { if s.over() { break } if std::time::Instant::now() >= end { return Err(w) } after(Duration::from_millis(50)).await.ok(); }
        if s.version_of(path) != at { return Err(lsp::STALE_ASK.into()) }
        let r = s.request(method, p.clone()).await.map_err(|_| "The language helper stopped".to_string())?;
        if matches!(&r, Err(e) if e == lsp::BUSY) { return Err(lsp::BUSY.into()) }
        if s.reading() == Reading::Ready { return Ok(r) }
    }
}
/// A rename at a place of a file, as the open editors have the texts (path, language, text): every engine of the language that can,
/// together, also one that only starts now.
#[allow(clippy::too_many_arguments)]
pub async fn rename(hub: &Arc<Hub>, root: &str, path: &str, line: u32, col: u32, name: &str, open: &[(String, &'static str, Text)], tx: &futures::channel::mpsc::UnboundedSender<Event>) -> Result<Value, String> {
    let m = "textDocument/rename"; let end = std::time::Instant::now() + READS; let Some(g) = lsp::lang_info(path).map(|i| i.group) else { return Err("No language helper runs for this file".into()) };
    let Some(main) = (match hub.server_soon(root, path, tx) { Some(s) => s.get().await, None => None }) else { return Err("No language helper runs for this file".into()) };
    hub.know_extras(root, path).await;
    // (the better one first, then the file's own)
    let (first, more): (Vec<_>, Vec<_>) = hub.extras_soon(root, path, tx).into_iter().filter(|(g, _)| helps(g, m)).partition(|(x, _)| Some(*x) == better(g, m));
    let mut engines = vec![];
    for s in first.into_iter().map(|x| x.1).chain([Soon::Now(main)]).chain(more.into_iter().map(|x| x.1)) {
        let Some(s) = s.get().await else { continue };
        while s.reading() == Reading::Starting && !s.over() && std::time::Instant::now() < end { after(Duration::from_millis(50)).await.ok(); }
        // (without what it knows the others would rename a part)
        if s.reading() == Reading::Starting && !s.over() { return Err(format!("{}: Starting…", s.label)) }
        if !s.can("renameProvider") { continue }
        for (p, id, t) in open { if !s.sync(p, id, t) { return Err(lsp::STALE_ASK.into()) } }
        engines.push(s);
    }
    rename_by(engines, path, line, col, name).await
}
/// A rename by these engines, which were told the texts.
pub(super) async fn rename_by(engines: Vec<Arc<Server>>, path: &str, line: u32, col: u32, name: &str) -> Result<Value, String> {
    let asked = engines.iter().map(|s| whole(s.clone(), "textDocument/rename", path, json!({"textDocument": {"uri": lsp::uri_of(path)}, "position": {"line": line, "character": col}, "newName": name})));
    let (mut out, mut err) = (Value::Null, None);
    for r in futures::future::join_all(asked).await { match r? { Ok(v) => out = if out.is_null() { v } else { both_edits(out, v) }, Err(e) => { err.get_or_insert(e); } } }
    // (one that says it renames and gives nothing: never "Renamed (0 places)")
    if !super::lsp_edit::plan(&out).is_empty() { return Ok(out) }
    Err(err.unwrap_or_else(|| format!("{} cannot rename this", engines.first().map_or("The language helper", |s| s.label))))
}
/// What organizing a file's imports came to: its new text, or a command of the engine that sends the change itself.
pub enum Organized { Same, Text(String), Command(Arc<Server>, Value) }
/// Organize Imports, by hand and on save: the first engine that changes something does it, all its parts one after the other (one has
/// "Remove all unused imports" and "Sort use statements", each made for the text before the other).
pub async fn organize(engines: &[Arc<Server>], path: &str, lang_id: &str, text: &str) -> Result<Organized, String> {
    const OF: &str = "source.organizeImports"; let mut err = None;
    for s in engines.iter().filter(|s| s.can("codeActionProvider")) {
        let (mut now, mut done) = (text.to_string(), std::collections::HashSet::new());
        while done.len() < 4 {
            s.sync(path, lang_id, &now); let (line, col) = now.rsplit('\n').next().map_or((0, 0), |l| (now.matches('\n').count(), l.encode_utf16().count()));
            let p = json!({"textDocument": {"uri": lsp::uri_of(path)}, "range": {"start": {"line": 0, "character": 0}, "end": {"line": line, "character": col}}, "context": {"diagnostics": [], "only": [OF], "triggerKind": 1}});
            let v = match s.request("textDocument/codeAction", p).await { Ok(Ok(v)) => v, Ok(Err(e)) => { err.get_or_insert(e); break } Err(_) => break };
            // (an engine may answer with more than asked for)
            let ours = |a: &Value| a["disabled"].is_null() && match a["kind"].as_str() { Some(k) => k.starts_with(OF), None => a["title"].as_str().is_some_and(|t| t.to_lowercase().contains("import")) };
            let Some(mut a) = v.as_array().into_iter().flatten().find(|a| ours(a) && !done.contains(a["title"].as_str().unwrap_or(""))).cloned() else { break };
            done.insert(a["title"].as_str().unwrap_or("").to_string());
            if a["edit"].is_null() && !a["command"].is_string() { if let Ok(Ok(v)) = s.request("codeAction/resolve", a.clone()).await { a = v; } }
            if a["edit"].is_null() {
                let c = if a["command"].is_string() { a } else { a["command"].take() };
                if c["command"].is_string() && now == text { return Ok(Organized::Command(s.clone(), json!({"command": c["command"], "arguments": c["arguments"]}))) } continue
            }
            for (_, e) in super::lsp_edit::plan(&a["edit"]).there(&|p| p == path).texts.into_iter().filter(|(p, _)| p == path) { now = lsp_files::apply_edits(&now, &e).0; }
        }
        if now != text { return Ok(Organized::Text(now)) }
    }
    err.map_or(Ok(Organized::Same), Err)
}
/// Two texts as the one place where they differ: from, to, and what is there now.
pub fn differs<'a>(was: &str, now: &'a str) -> Option<(usize, usize, &'a str)> {
    if was == now { return None }
    let mut a = was.bytes().zip(now.bytes()).take_while(|(x, y)| x == y).count(); while !was.is_char_boundary(a) || !now.is_char_boundary(a) { a -= 1; }
    let mut b = was[a..].bytes().rev().zip(now[a..].bytes().rev()).take_while(|(x, y)| x == y).count(); while !was.is_char_boundary(was.len() - b) || !now.is_char_boundary(now.len() - b) { b -= 1; }
    Some((a, was.len() - b, &now[a..now.len() - b]))
}
impl Hub {
    /// The engines of a file whose own work is on its text (its own one, then the ones next to it: Ruff).
    pub fn workers(self: &Arc<Self>, root: &str, path: &str, tx: &futures::channel::mpsc::UnboundedSender<Event>) -> Vec<Arc<Server>> {
        self.server(root, path, tx).into_iter().chain(self.extras(root, path, tx).into_iter().filter(|s| helps(s.group, "textDocument/formatting"))).collect()
    }
    /// Waits until the other machine said which engines its files get (at most 5 s).
    async fn know_extras(self: &Arc<Self>, root: &str, path: &str) { for _ in 0..100 { if self.extras_known(root, path) { return } after(Duration::from_millis(50)).await.ok(); } }
    /// The engine to ask for something of a file that only one can answer (a rename, callers): the better one when it runs.
    pub fn soon_for(self: &Arc<Self>, root: &str, path: &str, method: &str, tx: &futures::channel::mpsc::UnboundedSender<Event>) -> Option<Soon> {
        let main = self.server_soon(root, path, tx); let Some(g) = lsp::lang_info(path).and_then(|i| better(i.group, method)) else { return main };
        self.extras_soon(root, path, tx).into_iter().find(|x| x.0 == g).map(|x| x.1).or(main)
    }
    /// How far the engine of a file is with its project (None: none runs, or it is ready).
    pub fn reading(&self, root: &str, path: &str) -> Option<Reading> { let g = lsp::lang_info(path)?.group; let s = self.servers.lock().unwrap().get(&self.key_of(root, g, path)).cloned()?; Some(s.reading()).filter(|r| *r != Reading::Ready) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_rename_is_what_both_engines_know() {
        let e = |l: u32, a: u32, b: u32| json!({"range": {"start": {"line": l, "character": a}, "end": {"line": l, "character": b}}, "newText": "x"});
        let ty = json!({"documentChanges": [{"textDocument": {"uri": "file:///m.py", "version": 4}, "edits": [e(1, 4, 9)]}]}); let py = json!({"changes": {"file:///m.py": [e(1, 4, 9), e(1, 2, 6), e(7, 0, 5)], "file:///v.py": [e(3, 1, 6)]}});
        let sorted = |v: &Value| { let mut p: Vec<(String, u32, u32)> = super::super::lsp_edit::plan(v).texts.into_iter().flat_map(|(f, l)| l.into_iter().map(move |e| (f.clone(), e.range.start.line, e.range.start.character))).collect(); p.sort(); p };
        let both = both_edits(ty.clone(), py.clone()); assert_eq!(sorted(&both), [("/m.py".to_string(), 1, 4), ("/m.py".into(), 7, 0), ("/v.py".into(), 3, 1)]); assert_eq!(both["documentChanges"].as_array().unwrap().iter().filter(|d| d["textDocument"]["version"] == 4).count(), 1, "made for that text");
        assert_eq!(both_edits(ty.clone(), json!(null)), ty); assert_eq!(both_edits(json!(null), py.clone()), py); assert_eq!(both_edits(ty.clone(), ty.clone()), ty); assert_eq!(sorted(&both_edits(py.clone(), ty)), [("/m.py".to_string(), 1, 2), ("/m.py".into(), 1, 4), ("/m.py".into(), 7, 0), ("/v.py".into(), 3, 1)]);
    }
    #[test]
    fn two_texts_differ_in_one_place() {
        assert_eq!(differs("a\nb\nc", "a\nx\nc"), Some((2, 3, "x"))); assert_eq!(differs("aa", "a"), Some((1, 2, ""))); assert_eq!(differs("é", "è"), Some((0, 2, "è"))); assert_eq!(differs("a", "a"), None);
    }
    #[test]
    fn two_engines_of_a_language_never_answer_the_same_twice() {
        for m in ["textDocument/completion", "textDocument/codeAction", "textDocument/formatting", "textDocument/hover"] { assert!(!helps("ty", m) && helps("ruff", m) && helps("laravel", m) && better("py", m).is_none(), "{m}"); }
        for m in ["textDocument/references", "textDocument/rename", "textDocument/implementation"] { assert!(helps("ty", m) && better("py", m) == Some("ty") && better("php", m).is_none(), "{m}"); }
    }
    #[test]
    fn places_come_once_in_every_form() {
        let r = |l: u32| json!({"start": {"line": l, "character": 3}, "end": {"line": l, "character": 5}});
        assert_eq!(places_of(&json!([{"uri": "file:///a.py", "range": r(1)}, {"uri": "file:///a.py", "range": r(1)}, {"targetUri": "file:///b.py", "targetRange": r(0), "targetSelectionRange": r(2)}])), [Place { path: "/a.py".into(), line: 1, col: 3 }, Place { path: "/b.py".into(), line: 2, col: 3 }]);
        assert_eq!(places_of(&json!({"uri": "file:///a.py", "range": r(1)})).len(), 1); assert!(places_of(&Value::Null).is_empty());
        // a class and its constructor: the constructor; two of a kind next to each other stay
        let l = |u: &str, a: u32, b: u32| json!({"targetUri": u, "targetRange": {"start": {"line": a, "character": 0}, "end": {"line": b, "character": 1}}, "targetSelectionRange": r(a)});
        let at = |v: Value| places_of(&v).iter().map(|p| p.line).collect::<Vec<_>>();
        assert_eq!(at(json!([l("file:///B.php", 4, 164), l("file:///B.php", 22, 30)])), [22]); assert_eq!(at(json!([l("file:///B.php", 4, 9), l("file:///B.php", 22, 30), l("file:///C.php", 0, 99)])), [4, 22, 0]);
    }
    /// While the engine reads the project, equal names are never the answer: what Tern can tell exactly is, else that it reads.
    /// With no engine the names are found, and said to be only that.
    #[test]
    fn while_the_project_is_read_no_equal_names_are_shown() {
        use std::sync::atomic::Ordering;
        let bin = lsp::fake::server("asking"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap(); let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php");
        let t = "<?php\nfar();\n"; std::fs::write(&a, t).unwrap(); std::fs::write(dir.join("b.php"), "<?php\nfunction far() {}\n").unwrap();
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let ask = |w: What| futures::executor::block_on(Ask::new(&hub, &root, &a, w, &tx).places(&Text::new(t.into()), 1, 1, "far"));
        let Ok(Found::Places { list, by: By::Name, .. }) = ask(What::Definition) else { panic!() }; assert_eq!((list.len(), list[0].line), (1, 1)); assert!(ask(What::Implementation).is_err());
        *hub.test_bin.lock().unwrap() = Some(bin.clone()); let s = (0..500).find_map(|_| { std::thread::sleep(Duration::from_millis(10)); hub.server(&root, &a, &tx) }).unwrap(); s.sync(&a, "php", t);
        let say = |k: &str| s.notify("test/send", json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": k, "title": "Indexing"}}})); let till = |f: &dyn Fn(&Reading) -> bool| assert!((0..500).any(|_| { std::thread::sleep(Duration::from_millis(10)); f(&s.reading()) }), "{:?}", s.reading());
        say("begin"); till(&|r| matches!(r, Reading::Project { what, .. } if !what.is_empty())); assert_eq!(ask(What::Definition), Ok(Found::Reading("Reading project…".into()))); assert_eq!(ask(What::Usages).map(|f| matches!(f, Found::Places { part: true, by: By::Engine, .. })), Ok(true), "what it has so far, said to be a part");
        say("end"); till(&|r| *r == Reading::Ready); assert!(matches!(ask(What::Definition), Ok(Found::Places { by: By::Name, .. })), "it is ready and does not know: the names, said so");
        drop(s); hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// An engine that answers from what it has read so far (Pyrefly) is asked for a rename when it has read all, its usages are never told
    /// as all of them, and one that does not get ready renames nothing.
    #[test]
    fn a_rename_waits_until_the_project_is_read() {
        use std::sync::atomic::Ordering;
        let bin = lsp::fake::server("half"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap(); let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.php"); let t = "<?php\nfar();\n"; std::fs::write(&a, t).unwrap();
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let s = (0..500).find_map(|_| { std::thread::sleep(Duration::from_millis(10)); hub.server(&root, &a, &tx) }).unwrap(); s.sync(&a, "php", t);
        let till = |f: &dyn Fn(&Reading) -> bool| assert!((0..500).any(|_| { std::thread::sleep(Duration::from_millis(10)); f(&s.reading()) }), "{:?}", s.reading()); let asked = |m: &str| lsp::fake::log(&bin).iter().filter(|l| l["m"] == format!("ask:{m}")).count();
        let say = |k: &str| s.notify("test/send", json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": k, "title": "Indexing"}}})); let reads = || { say("begin"); till(&|r| matches!(r, Reading::Project { what, .. } if !what.is_empty())); };
        let u = lsp::uri_of(&a); let r = json!({"start": {"line": 1, "character": 0}, "end": {"line": 1, "character": 3}}); let all = json!({"changes": {(u.clone()): [{"range": r, "newText": "near"}]}});
        std::fs::write(bin.with_file_name("answers.json"), json!({"textDocument/rename": all, "textDocument/references": {"in": [{"later": 1.5, "value": [{"uri": u, "range": r}]}, [{"uri": u, "range": r}, {"uri": format!("{u}x.php"), "range": r}]]}}).to_string()).unwrap();
        let go = || rename_by(vec![s.clone()], &a, 1, 0, "near");
        reads(); let s2 = s.clone(); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(400)); s2.notify("test/send", json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": "end"}}})); });
        let t0 = std::time::Instant::now(); assert!(futures::executor::block_on(go()).is_ok()); assert!(t0.elapsed() >= Duration::from_millis(350), "asked while it read"); assert_eq!(asked("textDocument/rename"), 1);
        // its usages: the reading ends after it was asked and before it answers
        reads(); let (s2, b2) = (s.clone(), bin.clone()); std::thread::spawn(move || { lsp::fake::wait(&b2, "the question", |l| l.iter().any(|m| m["m"] == "ask:textDocument/references")); s2.notify("test/send", json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": "end"}}})); });
        let used = futures::executor::block_on(Ask::new(&hub, &root, &a, What::Usages, &tx).places(&Text::new(t.into()), 1, 1, "far")); assert!(matches!(&used, Ok(Found::Places { list, part: false, .. }) if list.len() == 2), "{used:?}");
        // it never gets ready: said, nothing renamed; the text changed while it waited: the place is not the same any more
        reads(); assert_eq!(futures::executor::block_on(go()), Err("Reading project…".into())); assert_eq!(asked("textDocument/rename"), 1);
        let s2 = s.clone(); let (a2, h) = (a.clone(), go()); std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(300)); s2.sync(&a2, "php", "<?php\n\nfar();\n"); s2.notify("test/send", json!({"method": "$/progress", "params": {"token": "t", "value": {"kind": "end"}}})); });
        assert_eq!(futures::executor::block_on(h), Err(lsp::STALE_ASK.into()));
        // Pyrefly says it in its log: from its start on it is not taken for ready until then
        let y = format!("{root}/a.py"); let p = (0..500).find_map(|_| { std::thread::sleep(Duration::from_millis(10)); hub.server(&root, &y, &tx) }).unwrap(); assert_eq!(p.label, "Pyrefly");
        let line = |l: &str| p.notify("test/err", json!({"line": l})); let till = |f: &dyn Fn(&Reading) -> bool| assert!((0..500).any(|_| { std::thread::sleep(Duration::from_millis(10)); f(&p.reading()) }), "{:?}", p.reading());
        line(" INFO Populating up to 50000 files in the workspace (\"/p\")."); till(&|r| matches!(r, Reading::Project { what, .. } if !what.is_empty())); line(" INFO Populated all files in the workspace, prepare to recheck open files."); till(&|r| *r == Reading::Ready);
        drop(p); drop(s); hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// The second engine of a language (Python's ty) that only starts while a rename or usages are asked for is waited for: without it
    /// both would be told as whole with its places missing.
    #[test]
    fn a_rename_without_an_engine_that_still_starts_is_none() {
        use std::sync::atomic::Ordering;
        let bin = lsp::fake::server("slow"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap(); let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.py"); let t = "far()\n"; std::fs::write(&a, t).unwrap();
        super::super::lsp_recipes::set_in_use(&root, "py", Some("pyrefly")); super::super::lsp_recipes::set_in_use(&root, "ty", Some("ty"));
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        let s = (0..500).find_map(|_| { std::thread::sleep(Duration::from_millis(10)); hub.server(&root, &a, &tx) }).unwrap(); s.sync(&a, "py", t); s.notify("test/err", json!({"line": " INFO Populated all files in the workspace"}));
        assert!((0..500).any(|_| { std::thread::sleep(Duration::from_millis(10)); s.reading() == Reading::Ready })); hub.stop_key(&super::super::lsp_project::name(&root, &root, "ty")); hub.test_pause.store(4000, Ordering::Relaxed);
        let r = futures::executor::block_on(rename(&hub, &root, &a, 0, 1, "near", &[(a.clone(), "python", Text::new(t.into()))], &tx)); assert_eq!(r, Err("ty: Starting…".into())); assert!(!lsp::fake::log(&bin).iter().any(|l| l["m"] == "textDocument/rename"));
        hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    #[test]
    fn an_engine_that_starts_is_not_left_out() {
        use std::sync::atomic::Ordering;
        let bin = lsp::fake::server("late"); let dir = std::fs::canonicalize(bin.parent().unwrap()).unwrap().join("proj"); std::fs::create_dir_all(&dir).unwrap(); let root = dir.to_string_lossy().to_string(); let a = format!("{root}/a.py"); let t = "far()\n"; std::fs::write(&a, t).unwrap();
        super::super::lsp_recipes::set_in_use(&root, "py", Some("pyrefly")); super::super::lsp_recipes::set_in_use(&root, "ty", Some("ty"));
        let hub = Arc::new(Hub::default()); hub.off.store(true, Ordering::Relaxed); *hub.test_bin.lock().unwrap() = Some(bin.clone()); let (tx, _rx) = futures::channel::mpsc::unbounded();
        for what in ["rename", "usages"] {
            hub.stop_root(None); hub.test_pause.store(0, Ordering::Relaxed); let _ = std::fs::remove_file(bin.with_file_name("log"));
            let s = (0..500).find_map(|_| { std::thread::sleep(Duration::from_millis(10)); hub.server(&root, &a, &tx) }).unwrap(); assert_eq!(s.group, "py"); s.sync(&a, "py", t); s.notify("test/err", json!({"line": " INFO Populated all files in the workspace"}));
            assert!((0..500).any(|_| { std::thread::sleep(Duration::from_millis(10)); s.reading() == Reading::Ready })); hub.stop_key(&super::super::lsp_project::name(&root, &root, "ty")); hub.test_pause.store(400, Ordering::Relaxed);
            let asked = |m: &str| lsp::fake::log(&bin).iter().filter(|l| l["m"] == m).count(); let words = Text::new(t.into());
            match what {
                "rename" => { assert!(futures::executor::block_on(rename(&hub, &root, &a, 0, 1, "near", &[(a.clone(), "python", words)], &tx)).is_ok()); assert_eq!(asked("textDocument/rename"), 2, "both engines"); }
                _ => { assert!(futures::executor::block_on(Ask::new(&hub, &root, &a, What::Usages, &tx).places(&words, 0, 1, "far")).is_ok()); assert_eq!(asked("textDocument/references"), 3, "both engines, the one that started again when it was ready"); }
            }
        }
        hub.stop_root(None); let _ = std::fs::remove_dir_all(bin.parent().unwrap());
    }
    /// The real engines through Tern's own client (by hand: `TERN_REAL_ASK=questions.json TERN_SERVERS_DIR=… cargo test real_engines -- --ignored`):
    /// {root, ready: {…}, ask: [{id, what | method, path, text?, line, col, word, params?}]} → the answers in `<file>.out`.
    #[test] #[ignore = "needs the real engines and projects"]
    fn real_engines_answer_through_terns_client() {
        let f = std::env::var("TERN_REAL_ASK").unwrap(); let q: Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap(); let root = q["root"].as_str().unwrap().to_string();
        let hub = Arc::new(Hub::default()); let (tx, mut rx) = futures::channel::mpsc::unbounded(); let t0 = std::time::Instant::now(); let mut out = vec![]; let mut n = 0u32;
        // what engines send by themselves: problems, and edits a command of theirs asks for (said to be done, and kept)
        let (diags, edits) = (Arc::new(std::sync::Mutex::new(std::collections::HashMap::<String, Vec<lsp_types::Diagnostic>>::new())), Arc::new(std::sync::Mutex::new(Vec::<Value>::new())));
        { let (d, e) = (diags.clone(), edits.clone()); std::thread::spawn(move || while let Some(ev) = futures::executor::block_on(futures::StreamExt::next(&mut rx)) { match ev { Event::Diagnostics(u, l) => { d.lock().unwrap().insert(lsp::path_of(&u), l); } Event::ApplyEdit(v, r) => { e.lock().unwrap().push(v); r.applied(None); } _ => {} } }); }
        hub.own_list.store(true, std::sync::atomic::Ordering::Relaxed); // (as the window does)
        if let Some(t) = q["tags"].as_str() { hub.go_tags.lock().unwrap().insert(root.clone(), t.into()); }
        if q["open_project"] == true { hub.open_project(&root, &tx); }
        let mut one = |a: &Value| {
            if let Some(c) = a["sh"].as_str() { let ok = std::process::Command::new("/bin/sh").args(["-c", c]).current_dir(&root).status().is_ok_and(|s| s.success()); std::thread::sleep(Duration::from_millis(a["wait"].as_u64().unwrap_or(0))); return json!({"id": a["id"], "ms": 0, "at": t0.elapsed().as_millis() as u64, "r": {"error": if ok { "done" } else { "failed" }}}) }
            if let Some(q) = a["symbols"].as_str() { let t = std::time::Instant::now(); let l = futures::executor::block_on(symbols(&hub, &root, q)); return json!({"id": a["id"], "ms": t.elapsed().as_millis() as u64, "at": t0.elapsed().as_millis() as u64, "r": {"places": l.iter().take(5).map(|s| json!([format!("{} {}", s.name, s.at.path), s.at.line, s.at.col])).collect::<Vec<_>>()}}) }
            if let Some(m) = a["moves"].as_array() { let m: Vec<(String, String, bool)> = serde_json::from_value(json!(m)).unwrap(); let t = std::time::Instant::now(); let v = hub.will_rename(&root, &m).map(|f| f()); return json!({"id": a["id"], "ms": t.elapsed().as_millis() as u64, "at": t0.elapsed().as_millis() as u64, "r": {"asked": v.is_some(), "value": v}}) }
            let path = a["path"].as_str().unwrap(); let text = a["text"].as_str().map(str::to_string).unwrap_or_else(|| std::fs::read_to_string(path).unwrap()); n += 1; let text = Text::new(text);
            let (line, col) = (a["line"].as_u64().unwrap() as u32, a["col"].as_u64().unwrap() as u32); let t = std::time::Instant::now();
            let r = match a["what"].as_str() {
                Some(w) => { let w = match w { "def" => What::Definition, "type" => What::Type, "impl" => What::Implementation, _ => What::Usages };
                    match futures::executor::block_on(Ask::new(&hub, &root, path, w, &tx).places(&text, line, col, a["word"].as_str().unwrap_or(""))) { Ok(Found::Places { list, by, part }) => json!({"by": format!("{by:?}"), "part": part, "places": list.iter().map(|p| json!([p.path, p.line, p.col])).collect::<Vec<_>>()}), Ok(Found::Reading(w)) => json!({"reading": w}), Ok(Found::Nothing) => json!({"places": []}), Err(e) => json!({"error": e}) } }
                None => { let m = a["method"].as_str().unwrap(); let mut p = a["params"].as_object().cloned().unwrap_or_default(); if m.starts_with("textDocument/") && a["raw"] != true { p.insert("textDocument".into(), json!({"uri": lsp::uri_of(path)})); p.insert("position".into(), json!({"line": line, "character": col})); }
                    match hub.soon_for(&root, path, m, &tx).and_then(|s| futures::executor::block_on(s.get())) { None => json!({"error": "none runs"}), Some(s) => {
                        let id = lsp::lang_info(path).unwrap().lang_id; let ask = |m: &str, p: Value| futures::executor::block_on(s.ask(path, id, &text, m, p));
                        // (`settle`: the text is told and its problems waited for, as long as that; a code action is asked with those on its lines)
                        if let Some(ms) = a["settle"].as_u64() { let before = diags.lock().unwrap().remove(path); s.sync(path, id, &text); let end = std::time::Instant::now() + Duration::from_millis(ms); while std::time::Instant::now() < end && (a["whole"] == true || diags.lock().unwrap().get(path).is_none_or(|d| d.is_empty())) { std::thread::sleep(Duration::from_millis(50)); } if let Some(b) = before { diags.lock().unwrap().entry(path.to_string()).or_insert(b); } }
                        let found = diags.lock().unwrap().get(path).cloned().unwrap_or_default();
                        if m == "problems" { return json!({"id": a["id"], "ms": t.elapsed().as_millis() as u64, "at": t0.elapsed().as_millis() as u64, "r": {"by": s.label, "value": found}}) }
                        if let Some(r) = a.get("range") { p.insert("range".into(), r.clone()); }
                        if m.ends_with("codeAction") && a["raw"] != true { let (x, y) = (a["range"]["start"]["line"].as_u64().unwrap() as u32, a["range"]["end"]["line"].as_u64().unwrap() as u32); let mut c = a["context"].clone(); if !c.is_object() { c = json!({}); } c["triggerKind"] = json!(1); c["diagnostics"] = json!(found.iter().filter(|d| d.range.start.line <= y && d.range.end.line >= x).collect::<Vec<_>>()); p.insert("context".into(), c); }
                        // (a rename as the window does it: every engine of the language)
                        let mut r = if m == "textDocument/rename" { futures::executor::block_on(rename(&hub, &root, path, line, col, a["params"]["newName"].as_str().unwrap_or("renamed_xyz"), &[(path.to_string(), id, text.clone())], &tx)) } else { ask(m, Value::Object(p)) };
                        // `then`: the next question about the first of the answer, or about the one whose name has `pick` in it
                        let all = r.as_ref().ok().cloned(); for n in a["then"].as_array().into_iter().flatten() { let l = r.as_ref().ok().cloned().unwrap_or_default(); let l = l.as_array().or(l["items"].as_array()).cloned().unwrap_or_else(|| vec![l]);
                            let Some(i) = l.into_iter().find(|i| n["pick"].as_str().is_none_or(|w| ["title", "label", "name"].iter().any(|k| i[*k].as_str().is_some_and(|t| t.to_lowercase().contains(&w.to_lowercase()))))).filter(|i| !i.is_null()) else { r = Err("not in the answer".into()); break };
                            r = match n["method"].as_str().unwrap() {
                                "edit" => { let mut i = i; if i["edit"].is_null() && s.caps.lock().unwrap()["codeActionProvider"]["resolveProvider"] == true { if let Ok(x) = ask("codeAction/resolve", i.clone()) { i = x; } }
                                    if i["edit"].is_null() && !i["command"].is_null() { let c = if i["command"].is_string() { i.clone() } else { i["command"].clone() }; edits.lock().unwrap().clear(); let said = ask("workspace/executeCommand", json!({"command": c["command"], "arguments": c["arguments"]})); let e = edits.lock().unwrap().pop(); i["edit"] = json!(e); i["said"] = json!(format!("{said:?}")); }
                                    Ok(i) }
                                "completionItem/resolve" => ask("completionItem/resolve", i), m => ask(m, json!({"item": i})) }; }
                        if m.ends_with("prepareCallHierarchy") && a["then"].is_null() && a["raw"] != true { if let Some(i) = r.as_ref().ok().and_then(|v| v.get(0)).cloned() { r = ask("callHierarchy/incomingCalls", json!({"item": i})); } }
                        let titles: Vec<Value> = all.as_ref().filter(|_| !a["then"].is_null()).and_then(|v| v.as_array()).map(|v| v.iter().filter_map(|i| i.get("title").map(|t| json!([t, i["kind"]]))).collect()).unwrap_or_default();
                        json!({"by": s.label, "value": r.as_ref().ok(), "error": r.as_ref().err(), "titles": titles}) } } }
            };
            json!({"id": a["id"], "ms": t.elapsed().as_millis() as u64, "at": t0.elapsed().as_millis() as u64, "r": r})
        };
        for a in q["ready"].as_array().into_iter().flatten() { for _ in 0..120 { let r = one(a); let ok = r["r"]["by"] == "Engine" && r["r"]["part"] != true; out.push(r); if ok { break } std::thread::sleep(Duration::from_millis(250)); } }
        for a in q["ask"].as_array().into_iter().flatten() { out.push(one(a)); }
        // `live`: two pipes; one question a line in, its answer a line out (with what the engine sent by itself)
        if let Some([i, o]) = q["live"].as_array().map(|v| [v[0].as_str().unwrap(), v[1].as_str().unwrap()]) { use std::io::{BufRead, Write};
            let (r, mut w) = (std::io::BufReader::new(std::fs::File::open(i).unwrap()), std::fs::OpenOptions::new().write(true).open(o).unwrap());
            for l in r.lines() { let a: Value = serde_json::from_str(&l.unwrap()).unwrap(); let mut v = one(&a); v["diags"] = json!(a["path"].as_str().and_then(|p| diags.lock().unwrap().get(p).cloned())); v["edits"] = json!(std::mem::take(&mut *edits.lock().unwrap())); writeln!(w, "{v}").unwrap(); w.flush().unwrap(); } }
        let run = hub.running(&root); let kb = lsp::memory_of(&run.iter().map(|x| x.1.clone()).collect::<Vec<_>>());
        let engines: Vec<Value> = run.iter().zip(kb).map(|((k, s), kb)| json!([k, s.label, kb, s.reading().words()])).collect();
        std::fs::write(format!("{f}.out"), serde_json::to_vec_pretty(&json!({"engines": engines, "status": hub.status.lock().unwrap().iter().map(|(k, v)| json!([k, v.0, format!("{:?}", v.1)])).collect::<Vec<_>>(), "answers": out})).unwrap()).unwrap(); hub.stop_root(None); std::thread::sleep(Duration::from_millis(500));
    }
}
