//! (0.18.2) The one place through which Tern puts a tool on a machine, in two kinds (`GENERAL` says which is which):
//!
//! - **By itself:** the small helpers every project has files for (CSS / HTML / JSON, YAML, Shell, Prettier), once per
//!   machine, in the background (`bring_general`), and their new versions with Tern's own.
//! - **Offered:** a language's helpers, its debugger, formatter and linter, and the database engines. The licence is the
//!   person's own choice, and Tern stays light: one question per language, Install / Not now.
//!
//! The code that downloads (`http::download*`) and the code that runs a package manager (`lsp_recipes::install`) want a
//! `Permit`, and only `permit` here gives one. (Not here: the browser on a server, set up when it is turned on, and a
//! project's own packages, which its helpers fetch as they always do.)
//!
//! The answers are the machine's, in `~/.tern/installs.json` where the tools run: yes counts for every project there,
//! "Not now" for one project, "Don't ask again" for the language. A project on another machine asks that machine (the
//! host op `installs`). The window only shows `question`, `list` and `state`, and passes the person's answer on.
use super::lsp_recipes::{self, InstallState, Recipe};
use serde::{Deserialize, Serialize};
use regex::Regex;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Settings' categories.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Language, Runtime, Debugger, Formatter, Database }
/// One tool Tern can set up: which language's question it belongs to, and what the person is told before the yes.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    pub id: &'static str,
    /// whose question it is part of (`LANGS`)
    pub lang: &'static str,
    pub kind: Kind,
    pub label: &'static str,
    /// what comes over the network, and what it takes on the disk when that is much more
    pub size: &'static str,
    /// where it comes from
    pub from: &'static str,
    pub licence: &'static str,
    /// the version Tern sets up (a yes is for this one)
    pub version: &'static str,
}
const fn part(id: &'static str, lang: &'static str, kind: Kind, label: &'static str, version: &'static str, size: &'static str, from: &'static str, licence: &'static str) -> Part { Part { id, lang, kind, label, size, from, licence, version } }
/// The languages (and the few things that are none) a question is about, by the name it says.
pub const LANGS: &[(&str, &str)] = &[("php", "PHP"), ("ts", "TypeScript / JavaScript"), ("vue", "Vue"), ("svelte", "Svelte"), ("py", "Python"), ("go", "Go"), ("rs", "Rust"), ("java", "Java"), ("kt", "Kotlin"),
    ("c", "C / C++"), ("web", "CSS, HTML and JSON"), ("yaml", "YAML"), ("sh", "Shell"), ("prettier", "Prettier"), ("duckdb", "DuckDB"), ("oracle", "Oracle")];
use Kind::*;
/// Every tool Tern can set up. The sizes were measured on 2026-12-24 (what the servers send; an npm helper's folder).
pub const PARTS: &[Part] = &[
    part("phpantom", "php", Language, "PHPantom", "1.1.0", "19 MB, 61 MB on disk", "GitHub: PHPantom-dev", "MIT"),
    part("intelephense", "php", Language, "Intelephense", "1.18.5", "141 MB on disk", "npm: Ben Mewburn", "Proprietary, free to use"),
    part("laravel-lsp", "php", Language, "Laravel LSP", "0.0.32", "under 50 MB", "Composer: Laravel", "MIT"),
    part("vtsls", "ts", Language, "vtsls", "0.2.9", "51 MB on disk", "npm: vtsls and Microsoft's TypeScript", "MIT, Apache-2.0"),
    part("vue-ls", "vue", Language, "Vue language server", "2.2.12", "53 MB on disk", "npm: Vue", "MIT"),
    part("svelte-ls", "svelte", Language, "Svelte language server", "0.19.3", "57 MB on disk", "npm: Svelte", "MIT"),
    part("pyrefly", "py", Language, "Pyrefly", "1.5.3", "16 MB, 32 MB on disk", "GitHub: pyrefly-org", "MIT"),
    part("ty", "py", Language, "ty", "1.5.0", "15 MB, 31 MB on disk", "GitHub: Astral", "MIT"),
    part("basedpyright", "py", Language, "basedpyright", "1.40.3", "70 MB", "PyPI: basedpyright, with its own Node", "MIT"),
    part("ruff", "py", Language, "Ruff", "0.17.8", "10 MB", "PyPI: Astral", "MIT"),
    part("django-stubs", "py", Language, "Django types", "6.1.3", "0.6 MB", "PyPI: typeddjango", "MIT"),
    part("go-sdk", "go", Runtime, "Go", "1.27.5", "68 MB, 272 MB on disk", "go.dev: the Go project", "BSD-3-Clause"),
    part("gopls", "go", Language, "gopls", "0.25.0", "20 MB, built with Go", "The Go project", "BSD-3-Clause"),
    part("rust-analyzer", "rs", Language, "rust-analyzer", "2026-12-14", "15 MB", "GitHub: rust-lang, or your rustup", "MIT, Apache-2.0"),
    part("jdtls", "java", Language, "Eclipse JDT LS", "1.64.0", "50 MB", "Eclipse", "EPL-2.0"),
    part("kotlin-lsp", "kt", Language, "Kotlin LSP", "271.3588.0", "375 MB, 1.1 GB on disk", "download.jetbrains.com", "Apache-2.0"),
    part("clangd", "c", Language, "clangd", "23.1.0", "117 MB", "GitHub: clangd", "Apache-2.0 with LLVM exception"),
    part("css-ls", "web", Language, "CSS language server", "4.10.0", "94 MB on disk, shared by the three", "npm: Microsoft's, packed by hrsh7th", "MIT"),
    part("html-ls", "web", Language, "HTML language server", "4.10.0", "94 MB on disk, shared by the three", "npm: Microsoft's, packed by hrsh7th", "MIT"),
    part("json-ls", "web", Language, "JSON language server", "4.10.0", "94 MB on disk, shared by the three", "npm: Microsoft's, packed by hrsh7th", "MIT"),
    part("yaml-ls", "yaml", Language, "YAML language server", "1.25.0", "26 MB on disk", "npm: Red Hat", "MIT"),
    part("bash-ls", "sh", Language, "Bash language server", "5.8.1", "18 MB on disk", "npm: bash-lsp", "MIT"),
    part("js-debug", "ts", Debugger, "js-debug", "1.151.0", "2 MB", "GitHub: Microsoft", "MIT"),
    part("debugpy", "py", Debugger, "debugpy", "1.8.23", "3 MB", "PyPI: Microsoft", "MIT"),
    part("php-debug", "php", Debugger, "PHP Debug", "1.40.2", "2 MB", "GitHub: Xdebug", "MIT"),
    part("delve", "go", Debugger, "Delve", "1.28.0", "25 MB, built with Go", "GitHub: go-delve", "MIT"),
    part("codelldb", "c", Debugger, "CodeLLDB", "1.12.3", "55 MB, 180 MB on disk", "GitHub: vadimcn", "MIT"),
    part("java-debug", "java", Debugger, "java-debug", "0.53.1", "3 MB", "Maven Central: Microsoft", "EPL-1.0"),
    part("prettier", "prettier", Formatter, "Prettier", "3.10.3", "12 MB on disk", "npm: Prettier", "MIT"),
    part("pint", "php", Formatter, "Laravel Pint", "1", "under 20 MB", "Composer: Laravel", "MIT"),
    part("rustfmt", "rs", Formatter, "rustfmt", "stable", "under 10 MB", "Your rustup", "MIT, Apache-2.0"),
    part("golangci-lint", "go", Formatter, "golangci-lint", "2.16.0", "15 MB", "GitHub: golangci", "GPL-3.0"),
    part("duckdb", "duckdb", Database, "DuckDB", super::db::duckget::VERSION, "28 MB", "GitHub: DuckDB", "MIT"),
    part("oracle", "oracle", Database, "Oracle Instant Client", "basic light", "48 MB", "oracle.com", "Oracle Free Distribution"),
];
/// The languages whose tools come with Tern: installed by itself, never asked about.
pub const GENERAL: &[&str] = &["web", "yaml", "sh", "prettier"];
pub fn general(id: &str) -> bool { part_of(id).is_some_and(|p| GENERAL.contains(&p.lang)) }
pub fn part_of(id: &str) -> Option<&'static Part> { PARTS.iter().find(|p| p.id == id) }
/// A question's name ("PHP"); the key itself for an unknown one.
pub fn lang_name(lang: &str) -> &str { LANGS.iter().find(|l| l.0 == lang).map_or(lang, |l| l.1) }

// ---------------------------------------------------------------------------------------------------- the answers
/// What the person answered on this machine.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    /// a tool and the version they said yes to
    #[serde(default)] pub yes: BTreeMap<String, String>,
    /// languages Tern never asks for again
    #[serde(default)] pub never: BTreeSet<String>,
    /// "Not now": the projects of each language that are not asked again
    #[serde(default)] pub not_now: BTreeMap<String, Vec<String>>,
    /// turned off in one project
    #[serde(default)] pub off: BTreeMap<String, Vec<String>>,
    /// what Tern set up here, and its version
    #[serde(default)] pub have: BTreeMap<String, String>,
    /// the tool chosen where a language has several (its group → the tool)
    #[serde(default)] pub engine: BTreeMap<String, String>,
    /// tools that come with Tern the person removed: not brought again
    #[serde(default)] pub gone: BTreeSet<String>,
    /// other machines with an older Tern, which installs all of them by itself: the tools the person said yes to there (`gate`)
    #[serde(default)] pub there: BTreeMap<String, BTreeSet<String>>,
}
/// (a list of projects never grows without end: the oldest go)
const MOST_PROJECTS: usize = 500;
fn add_to(list: &mut Vec<String>, root: &str) { list.retain(|r| r != root); list.push(root.to_string()); let n = list.len(); if n > MOST_PROJECTS { list.drain(..n - MOST_PROJECTS); } }
/// Where the answers are kept: this machine's, for all its windows, its engine and its Tern Server.
pub fn file() -> PathBuf {
    if let Some(p) = std::env::var_os("TERN_INSTALLS_FILE").filter(|p| !p.is_empty()) { return p.into() }
    // (tests: a file of their run, never the person's)
    if cfg!(test) { return std::env::temp_dir().join(format!("tern-test-installs-{}", std::process::id())).join("installs.json") }
    PathBuf::from(lsp_recipes::home()).join(".tern/installs.json")
}
pub fn book() -> Book { std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default() }
/// Change the answers: read, changed and written whole, with the file locked (another window or Tern Server too).
fn change<T>(f: impl FnOnce(&mut Book) -> T) -> Result<T, String> {
    let p = file(); let err = |e: std::io::Error| format!("{}: {e}", p.display());
    if let Some(d) = p.parent() { std::fs::create_dir_all(d).map_err(err)?; }
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(p.with_extension("lock")).map_err(err)?;
    lock.lock().map_err(err)?;
    let mut b = book(); let r = f(&mut b);
    let tmp = p.with_extension("new");
    std::fs::write(&tmp, serde_json::to_vec_pretty(&b).map_err(|e| e.to_string())?).and_then(|_| std::fs::rename(&tmp, &p)).map_err(err)?;
    Ok(r)
}
/// The person said yes to these tools here (Install, Update, Set up): the versions Tern sets up now.
pub fn allow(ids: &[&str]) -> Result<(), String> {
    change(|b| for p in ids.iter().filter_map(|i| part_of(i)) { b.gone.remove(p.id); b.yes.insert(p.id.into(), p.version.into()); b.never.remove(p.lang); b.not_now.remove(p.lang); })
}
/// (0.18.2) The yes to a language helper's group: the engine that is set up here for it, and what comes with it.
pub fn allow_group(group: &str) -> Result<(), String> { allow(&group_ids(group)) }
fn group_ids(group: &str) -> Vec<&'static str> { lsp_recipes::engine_here(lsp_recipes::group_of_lang(group)).map_or(vec![], |r| lsp_recipes::with_companions(r.id)) }
/// Which engine a language with several uses on this machine from now on ("": the one that is here, as before).
pub fn use_engine(id: &str) -> Result<(), String> {
    let r = lsp_recipes::recipe_id(id).filter(|r| lsp_recipes::has_choice(r.group)).ok_or_else(|| format!("{id} is no choice"))?;
    change(|b| { b.engine.insert(r.group.into(), r.id.into()); })
}
/// Whether this tool may be set up here: it comes with Tern (and was not removed), or the person said yes to the
/// version Tern would set up now.
pub fn allowed(id: &str) -> bool { part_of(id).is_some_and(|p| { let b = book(); if general(id) { !b.gone.contains(id) } else { b.yes.get(id).is_some_and(|v| v == p.version) } }) }
/// "Not now": this project is not asked again for the language; another one is.
pub fn not_now(lang: &str, root: &str) -> Result<(), String> { change(|b| add_to(b.not_now.entry(lang.into()).or_default(), root)) }
/// "Don't ask for PHP again", on this machine.
pub fn never(lang: &str) -> Result<(), String> { change(|b| { b.never.insert(lang.into()); }) }
/// Turned off in one project (all projects: Settings' switch, which the device keeps).
pub fn set_off(id: &str, root: &str, off: bool) -> Result<(), String> {
    change(|b| { let l = b.off.entry(id.into()).or_default(); if off { add_to(l, root) } else { l.retain(|r| r != root) } if l.is_empty() { b.off.remove(id); } })
}
pub fn is_off(id: &str, root: &str) -> bool { book().off.get(id).is_some_and(|l| l.iter().any(|r| r == root)) }

// ---------------------------------------------------------------------------------------------------- the permit
/// That one tool may be set up. Whatever downloads or installs wants one; only this module makes them.
#[derive(Debug)]
pub struct Permit { what: String }
impl Permit {
    pub fn what(&self) -> &str { &self.what }
    /// Tern itself (Tern Server's update): asked for by a person or a device, or Settings' "update by itself".
    pub(in crate::core) fn tern_itself() -> Permit { Permit { what: "tern".into() } }
    #[cfg(test)] pub fn test() -> Permit { Permit { what: "test".into() } }
}
/// That for a tool; Err: it is offered and there was no yes, in words for the person (`wanted` finds the tool in them again).
pub fn permit(id: &str) -> Result<Permit, String> {
    let p = part_of(id).ok_or_else(|| format!("Tern has no tool \"{id}\""))?;
    if allowed(id) { Ok(Permit { what: id.into() }) } else { Err(not_here(p)) }
}
/// What is said where a tool is missing that the person was not asked for, or said no to.
pub fn not_here(p: &Part) -> String { format!("{} is not installed on this machine ({}, from {}). Install it in Settings → Languages & Tools → {}", p.label, p.size, p.from, p.label) }
/// The tool an error of `permit` is about: the window offers Install for it.
pub fn wanted(err: &str) -> Option<&'static Part> { PARTS.iter().find(|p| err.contains(&not_here(p)) || err.contains(&older_there(p))) }

// ---------------------------------------------------------------------------------------------------- setting one up
/// A set-up here: its state, its cancel flag, and how many wait for it (each start counts one, each cancel takes one
/// off; it stops only when no one waits any more).
struct Job { st: InstallState, cancel: Arc<AtomicBool>, waiters: usize, /** its failure was said to who waited (`said`) */ said: bool }
static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);
fn jobs<T>(f: impl FnOnce(&mut HashMap<String, Job>) -> T) -> T { f(JOBS.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new)) }
fn set_job(key: &str, f: impl FnOnce(&mut InstallState)) { jobs(|m| if let Some(j) = m.get_mut(key) { f(&mut j.st) }) }
/// What a set-up does, when it may: (cancel, step) → done.
pub type Work = Box<dyn FnOnce(&Permit, &AtomicBool, &dyn Fn(&str)) -> Result<(), String> + Send>;

/// Set a tool up here, for a project (its runtimes are on PATH), in the background, once at a time; a failed or
/// cancelled one starts again. Refused when it is not `allowed`.
pub fn start(id: &str, root: &str) -> Result<InstallState, String> {
    let (i, r) = (id.to_string(), root.to_string());
    start_with(id, Box::new(move |p, cancel, step| set_up(p, &i, &r, cancel, step)))
}
/// The same with the work given (a test's own folder and programs).
pub fn start_with(id: &str, work: Work) -> Result<InstallState, String> {
    let permit = permit(id)?;
    let (label, version) = part_of(id).map_or((id, ""), |p| (p.label, p.version));
    let cancel = Arc::new(AtomicBool::new(false));
    if let Some(now) = jobs(|m| {
        if let Some(j) = m.get_mut(id).filter(|j| j.st.state == "running") { j.waiters += 1; return Some(j.st.clone()) }
        m.insert(id.into(), Job { st: InstallState { group: id.into(), label: label.into(), state: "running".into(), step: format!("Setting up {label}…"), error: None }, cancel: cancel.clone(), waiters: 1, said: false }); None
    }) { return Ok(now) }
    // (0.18.2) an engine set up for the first time where a language has several is the one the person wants; a new version of one is no choice
    let first = !ours(id);
    let key = id.to_string();
    std::thread::Builder::new().name("tern-install".into()).spawn(move || {
        // what it is built with comes first, when that is being set up too (Go, then gopls)
        while matches!(key.as_str(), "gopls" | "delve") && state("go-sdk").state == "running" && !cancel.load(Ordering::Relaxed) { set_job(&key, |st| st.step = "Waiting for Go…".into()); std::thread::sleep(std::time::Duration::from_millis(100)); }
        let r = work(&permit, &cancel, &|s| set_job(&key, |st| st.step = s.to_string()));
        // (stopped is stopped, whatever the program or the download said about it)
        let r = r.map_err(|e| if cancel.load(Ordering::Relaxed) { "Cancelled".into() } else { in_plain_words(part_of(&key).map_or(key.as_str(), |p| p.label), e) });
        if r.is_ok() { let _ = change(|b| { set_up_now(b, &key, version, first); }); }
        set_job(&key, |st| match r { Ok(()) => { st.state = "done".into(); st.step = format!("{} is set up", st.label); } Err(e) => { st.state = "failed".into(); st.error = Some(e); } });
    }).map_err(|e| e.to_string())?;
    Ok(state(id))
}
// ---------------------------------------------------------------------------------------------------- what comes with Tern
/// How long after a project opened the general helpers are brought, how often Node is looked for while there is none, and
/// how long after a failure (no network) they are tried again.
const BRING_AFTER: std::time::Duration = std::time::Duration::from_secs(5);
const LOOK_FOR_NODE: std::time::Duration = std::time::Duration::from_secs(300);
const BRING_AGAIN: std::time::Duration = std::time::Duration::from_secs(1800);
/// The general helpers this machine does not have in this Tern's version (`off`: turned off everywhere). The person's
/// own copy is as good; what they removed stays removed.
fn general_due(b: &Book, off: &[String], path_env: &str, here: &dyn Fn(&str) -> Option<String>) -> Vec<&'static str> {
    PARTS.iter().filter(|p| general(p.id) && !b.gone.contains(p.id)).filter(|p| {
        let r = recipe(p.id).map(|x| x.0); if r.is_some_and(|r| off.iter().any(|g| g == r.group)) { return false }
        match here(p.id) { Some(v) => v != p.version, None => !r.is_some_and(|r| r.bins.iter().any(|b| lsp_recipes::on_path(path_env, b.0).is_some())) }
    }).map(|p| p.id).collect()
}
/// One try: how long until the next one; None: nothing is left to do.
fn bring_round(due: &[&'static str], node: bool, cancelled: &mut BTreeSet<&'static str>, set_up: &dyn Fn(&'static str) -> Result<(), String>) -> Option<std::time::Duration> {
    let due: Vec<&'static str> = due.iter().filter(|i| !cancelled.contains(*i)).copied().collect(); if due.is_empty() { return None }
    // (Tern does not install Node; it waits for it and says nothing)
    if !node { return Some(LOOK_FOR_NODE) }
    let mut left = false;
    for i in due { match set_up(i) { Ok(()) => {} Err(e) if e == "Cancelled" => { cancelled.insert(i); } Err(_) => { left = true; break } } }
    left.then_some(BRING_AGAIN)
}
/// A project of this machine was opened: the general helpers come in the background, once per machine; whether they are
/// there is looked at once per run of Tern. Quiet: a failure is only in Settings, and tried again later.
pub fn bring_general(off: Vec<String>) {
    static ON: AtomicBool = AtomicBool::new(false);
    // (tests, the tour and the measuring scripts run on a made-up home: nothing is fetched for them)
    if cfg!(test) || std::env::var_os("TERN_NO_ENGINE").is_some() || ON.swap(true, Ordering::Relaxed) { return }
    let _ = std::thread::Builder::new().name("tern-general".into()).spawn(move || {
        super::findex::low_priority(); std::thread::sleep(BRING_AFTER); let mut cancelled = BTreeSet::new();
        loop {
            let path = lsp_recipes::login_path();
            let due = general_due(&book(), &off, &path, &version_here); let node = lsp_recipes::runtime_ok(&lsp_recipes::NODE, "", &path).is_ok();
            let set_up = |id: &'static str| { let mut s = start(id, "")?; while s.state == "running" { std::thread::sleep(std::time::Duration::from_millis(500)); s = state(id); } s.error.map_or(Ok(()), Err) };
            match bring_round(&due, node, &mut cancelled, &set_up) { Some(t) => std::thread::sleep(t), None => return }
        }
    });
}
/// A tool was set up: its version is kept, and the first time an engine is the one its language uses from then on.
fn set_up_now(b: &mut Book, id: &str, version: &str, first: bool) {
    b.have.insert(id.into(), version.into());
    if let Some(r) = lsp_recipes::recipe_id(id).filter(|r| first && lsp_recipes::has_choice(r.group)) { b.engine.insert(r.group.into(), r.id.into()); }
}
/// Where a tool's set-up stands: "none", "running" (its step), "done", "failed" (why).
pub fn state(id: &str) -> InstallState { jobs(|m| m.get(id).map(|j| j.st.clone())).unwrap_or_else(|| InstallState { group: id.into(), label: part_of(id).map_or("", |p| p.label).into(), state: "none".into(), step: String::new(), error: None }) }
/// Whether a failed set-up was said already; it is from now on (the next ask starts it again).
pub fn said(id: &str) -> bool { jobs(|m| m.get_mut(id).is_none_or(|j| std::mem::replace(&mut j.said, true))) }
/// One who waited stops waiting (its project closed); `now`: Cancel, for everyone who waits. What was set up so far
/// never counts as installed. Cancel takes the yes back too: it is asked again, never set up by itself after a restart.
pub fn cancel(id: &str, now: bool) {
    if now && state(id).state == "running" && book().yes.contains_key(id) { let _ = change(|b| b.yes.remove(id)); }
    jobs(|m| if let Some(j) = m.get_mut(id).filter(|j| j.st.state == "running") {
        j.waiters = if now { 0 } else { j.waiters.saturating_sub(1) };
        if j.waiters == 0 { j.cancel.store(true, Ordering::Relaxed); if now { j.st.step = format!("Cancelling the set-up of {}…", j.st.label); } }
    })
}
/// Why a set-up failed, for the person: without a network the reason and what to do, not a program's own pages of it.
fn in_plain_words(label: &str, e: String) -> String {
    static HOST: OnceLock<Regex> = OnceLock::new();
    if !no_network(&e) { return e }
    let host = HOST.get_or_init(|| Regex::new(r#"(?:https?://|ENOTFOUND |EAI_AGAIN |host='|lookup )([A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+)"#).unwrap()).captures(&e).map_or("the network", |c| c.get(1).unwrap().as_str());
    format!("{label} could not be downloaded: no connection to {host}. Check the network, then try again")
}
/// Whether a program (npm, pip, go, Composer) or Tern's own HTTPS says that there is no connection.
pub(in crate::core) fn no_network(e: &str) -> bool {
    static NO_NET: OnceLock<Regex> = OnceLock::new();
    NO_NET.get_or_init(|| Regex::new(r"ENOTCACHED|ENOTFOUND|EAI_AGAIN|ECONNREFUSED|ENETUNREACH|EHOSTUNREACH|ETIMEDOUT|NameResolutionError|NewConnectionError|(?i:dns error|no such host|could not resolve host|failed to resolve|network is unreachable|bad network settings)").unwrap()).is_match(e)
}
/// The recipe of a tool Tern sets up from one, and the folder it goes to.
fn recipe(id: &str) -> Option<(&'static Recipe, PathBuf)> {
    lsp_recipes::RECIPES.iter().chain(lsp_recipes::PARTS).chain(super::files::formatters::RECIPES).find(|r| r.id == id).map(|r| (r, lsp_recipes::servers_dir()))
        .or_else(|| super::dap_adapters::ADAPTERS.iter().find(|a| a.recipe.id == id).map(|a| (&a.recipe, super::dap_adapters::dir())))
}
fn set_up(permit: &Permit, id: &str, root: &str, cancel: &AtomicBool, step: &dyn Fn(&str)) -> Result<(), String> {
    if let Some((r, dir)) = recipe(id) {
        let path = super::runtimes::path_with(root, &lsp_recipes::login_path());
        let bin = lsp_recipes::install(permit, r, &dir, &path, cancel, step)?;
        return super::dap_adapters::after_install(id, &dir, &bin)
    }
    match id {
        "duckdb" => super::db::duckget::install(permit, cancel, step),
        "oracle" => super::db::ora::install(permit, cancel, step),
        _ => Err(format!("Tern has no tool \"{id}\"")),
    }
}

// ---------------------------------------------------------------------------------------------------- what is here
/// Whether a tool of Tern's own is on this machine (the person's own copies are found by `lsp_recipes::find` and the
/// others; this is what Remove takes away).
pub fn ours(id: &str) -> bool {
    if let Some((r, dir)) = recipe(id) { return lsp_recipes::tern_copy(r, &dir).is_some() }
    match id { "duckdb" => super::db::duckget::downloaded(), "oracle" => super::db::ora::client_installed(), _ => false }
}
/// The version of Tern's copy ("" when it is not known: set up before 0.18.2 by a package manager).
pub fn version_here(id: &str) -> Option<String> {
    if !ours(id) { return None }
    let p = part_of(id)?;
    if let Some(v) = book().have.get(id) { return Some(v.clone()) }
    // a release file says where it came from
    if let Some((r, dir)) = recipe(id) { if let Ok(from) = std::fs::read_to_string(dir.join(lsp_recipes::own_folder(r)).join(lsp_recipes::COMPLETE)) { return Some(if from.contains(p.version) { p.version.into() } else { lsp_recipes::version_in(&from) }) } }
    // (one a package manager set up before 0.18.2 says it itself, when it can)
    if let Some(v) = recipe(id).and_then(|(r, dir)| lsp_recipes::version_of_copy(r, &dir)) { return Some(v) }
    Some(match id { "duckdb" => super::db::duckget::version_here().unwrap_or_default(), _ => String::new() })
}
/// Take a tool of Tern's off this machine. It is not brought again, and its language is not asked about again by itself
/// (the status bar and Settings still offer it). The person's own copies are never touched.
pub fn remove(id: &str) -> Result<(), String> {
    let p = part_of(id).ok_or_else(|| format!("Tern has no tool \"{id}\""))?;
    if state(id).state == "running" { return Err(format!("{} is being set up: cancel that first", p.label)) }
    if let Some((r, dir)) = recipe(id) { lsp_recipes::uninstall(r, &dir)?; }
    else { match id { "duckdb" => super::db::duckget::remove()?, "oracle" => super::db::ora::remove()?, _ => {} } }
    jobs(|m| m.remove(id));
    change(|b| { b.yes.remove(id); b.have.remove(id); b.engine.retain(|_, e| e != id); if general(id) { b.gone.insert(id.into()); } else { b.never.insert(p.lang.into()); } })
}

/// A tool as the question and Settings show it.
fn row(p: &Part, b: &Book, root: &str) -> Value {
    let here = version_here(p.id);
    // (a copy whose version is not known is not called old)
    let update = here.as_deref().is_some_and(|v| !v.is_empty() && v != p.version);
    json!({"id": p.id, "lang": p.lang, "language": lang_name(p.lang), "kind": p.kind, "label": p.label, "size": p.size, "from": p.from, "licence": p.licence, "version": p.version,
        "here": here, "update": update, "yes": b.yes.get(p.id).is_some_and(|v| v == p.version),
        // the language helper's group, where a language has several: whether it is the one chosen here
        "group": lsp_recipes::recipe_id(p.id).map(|r| r.group), "chosen": b.engine.values().any(|e| e == p.id), "off": b.off.get(p.id).is_some_and(|l| l.iter().any(|r| r == root)), "job": state(p.id)})
}
/// Settings → Languages & Tools: every tool, with its state on this machine.
/// `used`: the project's language uses it; `yours`: the person's own copy, which Tern finds and never touches; `no_need`: nothing in
/// this project asks for it; `why`: what is wrong, or why another copy was passed over; `memory`: what it takes.
pub fn list(root: &str, java_home: &str) -> Value {
    let b = book(); let (used, debug) = (lsp_recipes::report(root, java_home), super::dap_adapters::report(root));
    let of = |l: &Value, k: &str, v: &str| l.as_array().into_iter().flatten().find(|u| u[k] == v).cloned().unwrap_or(Value::Null);
    let path = super::runtimes::path_with(root, &lsp_recipes::login_path());
    Value::Array(PARTS.iter().map(|p| {
        let mut v = row(p, &b, root);
        let yours = |f: &Value| f.as_str().filter(|_| v["here"].is_null()).map(str::to_string);
        let mine = match p.kind {
            Language => { let u = of(&used, "id", p.id); let y = yours(&u["found"]); add_report(&mut v, &u); y }
            Debugger => { let id = super::dap_adapters::ADAPTERS.iter().find(|a| a.recipe.id == p.id).map_or("", |a| a.id); yours(&of(&debug, "id", id)["found"]) }
            Runtime => lsp_recipes::go_for(&lsp_recipes::Runtime { min: (1, 21), ..lsp_recipes::GO }, "gopls", &path).ok().filter(|_| v["here"].is_null()).map(|p| p.to_string_lossy().into()),
            Formatter if p.id == super::golint::ID => { v["no_need"] = json!(!super::golint::wanted(root)); lsp_recipes::on_path(&path, p.id).filter(|_| v["here"].is_null()).map(|p| p.to_string_lossy().into()) }
            Database | Formatter => None,
        };
        if let Some(m) = mine { v["yours"] = json!(m); }
        // (one that comes with Tern and is not here: what it waits for)
        if general(p.id) && v["here"].is_null() && v["yours"].is_null() { if let Err(e) = lsp_recipes::runtime_ok(&lsp_recipes::NODE, p.label, &path) { v["why"] = json!(e); } }
        v
    }).collect())
}
/// What the look for a language's helper said (`lsp_recipes::report`), in a tool's row.
fn add_report(v: &mut Value, u: &Value) {
    let missing = u["missing"].as_str().unwrap_or("");
    v["used"] = json!(u["found"].is_string()); v["memory"] = u["note"].clone(); v["no_need"] = json!(u["auto_off"] == true || missing.starts_with("not-needed"));
    v["why"] = if u["why"].is_string() { u["why"].clone() } else if missing.is_empty() || missing.starts_with("not-") { Value::Null } else { json!(missing) };
}
/// "This project uses PHP. Install PHP support?": what is missing for a language in this project, or null: nothing is
/// missing, or the person answered already (`again`: they opened it themselves, from the status bar). The parts it
/// suggests are the language's helpers; the others (Choose…) can come with it.
pub fn question(root: &str, lang: &str, again: bool) -> Value {
    let b = book();
    if !again && answered(&b, root, lang) { return Value::Null }
    let want = needed(root, lang);
    if want.is_empty() { return Value::Null }
    let parts: Vec<Value> = PARTS.iter().filter(|p| p.lang == lang && !ours(p.id)).map(|p| { let mut v = row(p, &b, root); v["suggested"] = json!(want.contains(&p.id)); v }).collect();
    json!({"lang": lang, "name": lang_name(lang), "parts": parts})
}
/// "Not now" here, or "Don't ask again"; what comes with Tern is never a question.
fn answered(b: &Book, root: &str, lang: &str) -> bool { GENERAL.contains(&lang) || b.never.contains(lang) || b.not_now.get(lang).is_some_and(|l| l.iter().any(|r| r == root)) }
/// The question for one tool that is missing (a debugger, a formatter), with the language's others under Choose….
fn question_of(root: &str, id: &str) -> Value {
    let (b, lang) = (book(), part_of(id).map_or("", |p| p.lang));
    let parts: Vec<Value> = PARTS.iter().filter(|p| p.lang == lang && !ours(p.id)).map(|p| { let mut v = row(p, &b, root); v["suggested"] = json!(p.id == id); v }).collect();
    json!({"lang": lang, "name": lang_name(lang), "parts": parts})
}
/// The tools of a language this project needs and this machine does not have.
fn needed(root: &str, lang: &str) -> Vec<&'static str> {
    let mut out = vec![];
    for r in lsp_recipes::groups().filter_map(lsp_recipes::engine_here).filter(|r| part_of(r.id).is_some_and(|p| p.lang == lang)) {
        if lsp_recipes::wanted_in(r, root) && lsp_recipes::find(r.group, root, "").is_err_and(|e| e.starts_with("not-installed")) { out.push(r.id); }
    }
    // (0.18.2) Go itself, when none here can run or build its helper; what Django does not say about its own models
    if lang == "go" { let path = super::runtimes::path_with(root, &lsp_recipes::login_path()); let any = lsp_recipes::Runtime { min: (1, 21), ..lsp_recipes::GO }; if lsp_recipes::go_for(if out.is_empty() { &any } else { &lsp_recipes::GO }, "gopls", &path).is_err() { out.insert(0, "go-sdk"); } }
    if lang == "go" && super::golint::wanted(root) && super::golint::program(&super::runtimes::path_with(root, &lsp_recipes::login_path())).is_none() { out.push(super::golint::ID); }
    if lang == "py" && lsp_recipes::wants_django_types(root) { out.push("django-stubs"); }
    match lang { "duckdb" if !super::db::duckget::installed() => out.push("duckdb"), "oracle" if !super::db::ora::client_ready() => out.push("oracle"), _ => {} }
    out
}

// ---------------------------------------------------------------------------------------------------- the window, and other machines
/// What an older Tern on the other machine is answered with.
pub const OLDER: &str = "The other machine runs an older Tern: update Tern there to install tools from here";
/// Ask the machine a project is on (this one, or another): `list`, `question`, `answer`, `start`, `state`, `cancel`,
/// `remove`, `off`. Waits: not for the window's thread.
pub fn ask(root: &str, what: &str, mut args: Value) -> Result<Value, String> {
    args["do"] = json!(what); args["root"] = json!(root);
    if !super::remote::is_remote(root) { return host_call(&args) }
    if super::remote::has_cap(root, "asks_installs")? { super::remote::call(root, "installs", args) } else { older(root, what, &args) }
}
/// (0.18.2) **An older Tern on another machine installs by itself** what a request needs, also what is offered now (a
/// debugger, a formatter, a database engine). Asked before every such request: Ok on this machine, on one whose Tern asks itself, and where the
/// person said yes here; else the question's words (`wanted` finds the tool, as after a refusal of the machine's own).
pub fn gate(root: &str, id: &str) -> Result<(), String> {
    let (Some((machine, _)), Some(p)) = (super::remote::split(root), part_of(id)) else { return Ok(()) };
    if general(id) || super::remote::has_cap(root, "asks_installs")? || book().there.get(machine).is_some_and(|l| l.contains(id)) { return Ok(()) }
    Err(older_there(p))
}
fn older_there(p: &Part) -> String { format!("{} may be missing on that machine, and its older Tern would install it by itself ({}, from {}): update Tern there, or press Install", p.label, p.size, p.from) }
/// The engine an older Tern sets up for a language's group.
fn older_engine(group: &str) -> Option<&'static str> {
    match lsp_recipes::group_of_lang(group) { "php" => Some("intelephense"), "py" => Some("basedpyright"), g => lsp_recipes::recipe(g).map(|r| r.id) }
}
/// `ask` for a machine with an older Tern: the question and its answer are this device's.
fn older(root: &str, what: &str, a: &Value) -> Result<Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or(""); let lang = s("lang");
    let machine = super::remote::split(root).map_or("", |x| x.0).to_string(); let never_key = format!("{machine}/{lang}");
    let yes = |ids: Vec<String>| change(|b| { b.there.entry(machine.clone()).or_default().extend(ids.into_iter().filter(|i| part_of(i).is_some())); }).map(|_| json!(true));
    match what {
        "question" => {
            let b = book();
            if a["again"] != true && (GENERAL.contains(&lang) || b.never.contains(&never_key) || b.not_now.get(lang).is_some_and(|l| l.iter().any(|r| r == root))) { return Ok(Value::Null) }
            let want: Vec<&str> = match s("id") { "" => lsp_recipes::groups().filter(|g| older_engine(g).and_then(part_of).is_some_and(|p| p.lang == lang)).filter_map(older_engine).collect(), id => vec![id] };
            let parts: Vec<Value> = want.iter().filter_map(|i| part_of(i)).map(|p| { let mut v = row(p, &b, root); v["here"] = Value::Null; v["job"] = Value::Null; v["suggested"] = json!(true); v }).collect();
            Ok(if parts.is_empty() { Value::Null } else { json!({"lang": lang, "name": lang_name(lang), "parts": parts, "older": true}) })
        }
        "answer" => match s("answer") {
            "yes" => yes(a["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(str::to_string)).collect()),
            "not_now" => { not_now(lang, root)?; Ok(json!(true)) }
            "never" => { change(|b| { b.never.insert(never_key); })?; Ok(json!(true)) }
            x => Err(format!("\"{x}\" is no answer")),
        },
        "allow" => yes(match older_engine(s("group")).filter(|_| !s("group").is_empty()) { Some(e) => vec![e.to_string()], None => vec![s("id").to_string()] }),
        // what that machine has, as it says it itself (its helpers, on or off; nothing else can be told or changed from here)
        "list" => {
            let l = lsp_recipes::report_any(root, s("java_home")); if let Some(e) = l["error"].as_str() { return Err(e.into()) }
            let b = book();
            Ok(Value::Array(l.as_array().into_iter().flatten().filter_map(|u| {
                let g = u["group"].as_str()?; let p = u["id"].as_str().and_then(part_of).or_else(|| PARTS.iter().find(|p| p.label == u["label"] && p.kind == Language)).or_else(|| part_of(older_engine(g)?))?;
                let mut v = row(p, &b, root); v["here"] = Value::Null; v["update"] = json!(false); v["older"] = json!(true); v["group"] = json!(g); add_report(&mut v, u);
                if u["found"].is_string() { v["yours"] = u["found"].clone(); } v["job"] = u["install"].clone(); Some(v)
            }).collect()))
        }
        "allowed" => Ok(json!(older_engine(s("group")).is_some_and(|e| general(e) || book().there.get(&machine).is_some_and(|l| l.contains(e))))),
        _ => Err(OLDER.into()),
    }
}
/// The host's side of `ask`.
pub fn host_call(a: &Value) -> Result<Value, String> {
    let s = |k: &str| a[k].as_str().unwrap_or("");
    let (id, root, lang) = (s("id"), s("root"), s("lang"));
    Ok(match s("do") {
        "list" => list(root, s("java_home")),
        // ("id": the one tool a request needed; else the language's helpers)
        "question" if !id.is_empty() => if part_of(id).is_some_and(|p| !ours(p.id)) && (a["again"] == true || !answered(&book(), root, lang)) { question_of(root, id) } else { Value::Null },
        "question" => question(root, lang, a["again"] == true),
        // the person's answer: "yes" with the tools they chose, "not_now", "never"
        "answer" => match s("answer") {
            "yes" => { let ids: Vec<&str> = a["ids"].as_array().into_iter().flatten().filter_map(Value::as_str).collect(); allow(&ids)?; json!(ids.iter().map(|i| start(i, root)).collect::<Result<Vec<_>, _>>()?) }
            "not_now" => { not_now(lang, root)?; json!(true) }
            "never" => { never(lang)?; json!(true) }
            x => return Err(format!("\"{x}\" is no answer")),
        },
        "allow" => { if s("group").is_empty() { allow(&[id])? } else { allow_group(s("group"))? } json!(true) }
        // whether a helper may be set up for a file now (what comes with Tern is brought by `bring_general`: only waited for)
        "allowed" => { let l = group_ids(s("group")); json!(!l.is_empty() && l.iter().all(|i| if general(i) { state(i).state == "running" } else { allowed(i) })) }
        "general" => { bring_general(a["off"].as_array().into_iter().flatten().filter_map(|g| g.as_str().map(str::to_string)).collect()); json!(true) }
        "engine" => { use_engine(id)?; json!(true) }
        "start" => json!(start(id, root)?),
        "state" => json!(state(id)),
        "cancel" => { cancel(id, a["now"] == true); json!(true) }
        "remove" => { remove(id)?; json!(true) }
        "off" => { set_off(id, root, a["off"] == true)?; json!(true) }
        x => return Err(format!("this Tern does not know \"installs {x}\"")),
    })
}
/// Whether `dir` holds nothing but what Tern put there: only then a folder is removed whole.
pub(in crate::core) fn remove_folder(dir: &Path) -> Result<(), String> {
    if std::fs::symlink_metadata(dir).is_err() { return Ok(()) }
    let r = if dir.is_symlink() || dir.is_file() { std::fs::remove_file(dir) } else { std::fs::remove_dir_all(dir) };
    r.map_err(|e| format!("{}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn wait_for(id: &str) -> InstallState { for _ in 0..400 { let s = state(id); if s.state != "running" { return s } std::thread::sleep(std::time::Duration::from_millis(25)); } state(id) }

    /// Every recipe of a helper, a debugger or a formatter is a tool the person is told about first: its size, where
    /// it comes from, its licence, and the version Tern really sets up.
    #[test]
    fn every_tool_says_what_it_is_before_the_yes() {
        let recipes: Vec<&Recipe> = lsp_recipes::RECIPES.iter().chain(lsp_recipes::PARTS).chain(crate::core::files::formatters::RECIPES).chain(crate::core::dap_adapters::ADAPTERS.iter().map(|a| &a.recipe)).collect();
        for r in &recipes {
            let p = part_of(r.id).unwrap_or_else(|| panic!("{} is not in PARTS", r.id));
            assert!(!p.size.is_empty() && !p.from.is_empty() && !p.licence.is_empty() && !p.version.is_empty(), "{}", p.id);
            assert_eq!(p.label, r.label, "{}", p.id);
            use lsp_recipes::Install::*;
            match r.install {
                Npm(l) => assert!(l.iter().any(|x| x.ends_with(&format!("@{}", p.version))), "{}: {l:?} is not {}", p.id, p.version),
                Pip(x) => assert!(x.ends_with(&format!("=={}", p.version)), "{}: {x}", p.id),
                Go(x) => assert!(x.ends_with(&format!("@v{}", p.version)), "{}: {x}", p.id),
                Composer(x) => assert!(x.contains(p.version), "{}: {x}", p.id),
                Download(a) | Rustup(_, a) => for x in a { assert!(x.url.contains(p.version), "{}: {}", p.id, x.url) },
                Manual(_) => {}
            }
        }
        for p in PARTS {
            assert!(LANGS.iter().any(|l| l.0 == p.lang), "{}: no question \"{}\"", p.id, p.lang);
            assert!(recipe(p.id).is_some() || ["duckdb", "oracle"].contains(&p.id), "{} cannot be set up", p.id);
            assert_eq!(PARTS.iter().filter(|q| q.id == p.id).count(), 1);
        }
    }

    /// The owner's list (2026-12-25): which tool comes by itself; every other one is offered.
    #[test]
    fn the_list_of_what_comes_by_itself() {
        let l: Vec<&str> = PARTS.iter().filter(|p| general(p.id)).map(|p| p.id).collect(); assert_eq!(l, ["css-ls", "html-ls", "json-ls", "yaml-ls", "bash-ls", "prettier"]);
        // (all of them npm packages: they need Node, which Tern does not install)
        for i in l { assert!(matches!(recipe(i).unwrap().0.install, lsp_recipes::Install::Npm(_)), "{i}"); }
        for g in GENERAL { assert!(LANGS.iter().any(|l| l.0 == *g), "{g}"); }
    }
    /// A general helper comes without a question, once: not the person's own, not one turned off or removed; a new version
    /// comes too. Without Node, or after a failure, later and quietly; a cancelled one not again.
    #[test]
    fn a_general_helper_comes_without_a_question() {
        let d = std::env::temp_dir().join(format!("tern-general-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); std::fs::write(d.join("yaml-language-server"), "").unwrap(); let own = d.to_string_lossy().to_string();
        let none = |_: &str| None; let mut b = Book::default();
        assert_eq!(general_due(&b, &[], "/nowhere", &none), ["css-ls", "html-ls", "json-ls", "yaml-ls", "bash-ls", "prettier"]);
        assert_eq!(general_due(&b, &["sh".into()], &own, &none), ["css-ls", "html-ls", "json-ls", "prettier"], "off; the person's own");
        let old = |i: &str| Some(if i == "css-ls" { "4.8.0".to_string() } else { part_of(i).unwrap().version.to_string() }); assert_eq!(general_due(&b, &[], "/nowhere", &old), ["css-ls"], "a new version");
        b.gone.insert("prettier".into()); assert!(!general_due(&b, &[], "/nowhere", &none).contains(&"prettier"), "removed stays removed");
        let ran = std::cell::RefCell::new(vec![]); let mut c = BTreeSet::new(); let due = ["css-ls", "yaml-ls"];
        assert_eq!(bring_round(&due, false, &mut c, &|_| panic!("no Node")), Some(LOOK_FOR_NODE));
        assert_eq!(bring_round(&due, true, &mut c, &|i| { ran.borrow_mut().push(i); Err("no network".into()) }), Some(BRING_AGAIN)); assert_eq!(ran.take(), ["css-ls"], "the others are not tried without a network");
        assert_eq!(bring_round(&due, true, &mut c, &|i| { ran.borrow_mut().push(i); if i == "css-ls" { Err("Cancelled".into()) } else { Ok(()) } }), None); assert_eq!(ran.take(), due);
        assert_eq!(bring_round(&due[..1], true, &mut c, &|_| panic!("cancelled")), None); assert_eq!(bring_round(&[], false, &mut c, &|_| panic!()), None);
        // no question for it, and it may be set up; a language's helper is asked about and may not
        for l in GENERAL { assert!(question("/p", l, false).is_null(), "{l}"); assert!(host_call(&json!({"do": "question", "lang": l, "id": PARTS.iter().find(|p| p.lang == *l).unwrap().id, "root": "/p"})).unwrap().is_null()); }
        assert!(allowed("html-ls") && permit("html-ls").is_ok()); let _ = std::fs::remove_dir_all(&d);
    }
    /// An installs.json of an earlier build of 0.18.2 loads (what it does not know is left out).
    #[test]
    fn an_earlier_builds_answers_load() {
        let b: Book = serde_json::from_str(r#"{"yes": {"browser": "1.66.0", "css-ls": "4.10.0", "gopls": "0.25.0"}, "never": ["browser", "web"], "not_now": {"php": ["/p"]}, "off": {}, "have": {"browser": "1"}, "engine": {"php": "phpantom"}, "there": {"m": ["duckdb"]}, "older": 1}"#).unwrap();
        assert!(b.yes.contains_key("gopls") && b.gone.is_empty() && general_due(&b, &[], "/nowhere", &|_| None).len() == 6 && part_of("browser").is_none());
    }

    /// What is offered: without the yes nothing runs; with it, once; Not now is for one project, never is for all, a new
    /// version is a new question; Remove takes the yes away.
    #[test]
    fn a_languages_helper_does_not_come_without_a_yes() {
        let ran = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let work = |ok: bool| -> Work { let r = ran.clone(); Box::new(move |p, _, step| { assert_eq!(p.what(), "codelldb"); step("Working…"); r.fetch_add(1, Ordering::SeqCst); if ok { Ok(()) } else { Err("no network".into()) } }) };
        let e = start_with("codelldb", work(true)).unwrap_err();
        assert!(e.contains("is not installed on this machine (55 MB, 180 MB on disk, from GitHub: vadimcn)"), "{e}");
        assert_eq!((wanted(&e).map(|p| p.id), wanted("npm: not found").map(|p| p.id), state("codelldb").state.as_str(), ran.load(Ordering::SeqCst)), (Some("codelldb"), None, "none", 0));
        allow(&["codelldb"]).unwrap();
        start_with("codelldb", work(false)).unwrap();
        assert_eq!(wait_for("codelldb").error.as_deref(), Some("no network"));
        start_with("codelldb", work(true)).unwrap();
        assert_eq!((wait_for("codelldb").state.as_str(), ran.load(Ordering::SeqCst)), ("done", 2));
        assert_eq!(book().have.get("codelldb").map(String::as_str), Some("1.12.3"));
        // a yes to an older version is no yes to this one
        change(|b| { b.yes.insert("codelldb".into(), "4.0.0".into()); }).unwrap();
        assert!(!allowed("codelldb") && permit("codelldb").is_err() && permit("no-such-tool").is_err());
        allow(&["codelldb"]).unwrap();
        remove("codelldb").unwrap();
        assert!(!allowed("codelldb") && book().never.contains("c"), "removed: not set up again, not asked for again by itself");
        // one that comes with Tern, removed, is not brought again; Install brings it back
        remove("bash-ls").unwrap(); assert!(!allowed("bash-ls") && book().gone.contains("bash-ls") && !book().never.contains("sh")); allow(&["bash-ls"]).unwrap(); assert!(allowed("bash-ls"));
    }

    /// (0.18.2) The engine set up for the first time is the one that is used from then on; a new version of one changes no choice; the
    /// yes to a language is the yes to all that is set up for it.
    #[test]
    fn setting_an_engine_up_chooses_it() {
        let mut b = Book::default(); let php = |b: &Book| b.engine.get("php").cloned();
        set_up_now(&mut b, "phpantom", "1.1.0", true); assert_eq!(php(&b).as_deref(), Some("phpantom")); set_up_now(&mut b, "intelephense", "1.18.5", false); assert_eq!(php(&b).as_deref(), Some("phpantom"), "an update of the other one");
        set_up_now(&mut b, "intelephense", "1.18.5", true); assert_eq!(php(&b).as_deref(), Some("intelephense")); set_up_now(&mut b, "gopls", "0.25.0", true); assert_eq!((b.engine.len(), b.have.len()), (1, 3));
        assert_eq!(serde_json::from_str::<Book>(&serde_json::to_string(&b).unwrap()).unwrap(), b);
        assert!(use_engine("gopls").is_err(), "Go has one"); allow_group("rs").unwrap(); assert!(allowed("rust-analyzer")); assert_eq!(group_ids("go"), ["gopls"]);
        assert_eq!(host_call(&json!({"do": "allowed", "group": "nothing"})), Ok(json!(false)));
    }

    /// The question: asked once per project after Not now, in every project until then, and not after "don't ask again";
    /// what the person opens themselves is always answered.
    #[test]
    fn not_now_is_for_one_project_and_never_for_all() {
        let (a, b) = (std::env::temp_dir().join("tern-q-a").to_string_lossy().to_string(), std::env::temp_dir().join("tern-q-b").to_string_lossy().to_string());
        let ask = |root: &str, again: bool| !question(root, "duckdb", again).is_null();
        if crate::core::db::duckget::installed() { return }
        assert!(ask(&a, false) && ask(&b, false));
        host_call(&json!({"do": "answer", "answer": "not_now", "lang": "duckdb", "root": a})).unwrap();
        assert_eq!((ask(&a, false), ask(&b, false), ask(&a, true)), (false, true, true));
        host_call(&json!({"do": "answer", "answer": "never", "lang": "duckdb", "root": b})).unwrap();
        assert_eq!((ask(&b, false), ask(&b, true)), (false, true));
        let q = question(&a, "duckdb", true);
        assert_eq!((q["name"].as_str(), q["parts"][0]["id"].as_str(), q["parts"][0]["suggested"].as_bool(), q["parts"][0]["size"].as_str()), (Some("DuckDB"), Some("duckdb"), Some(true), Some("28 MB")));
        // turned off in one project only
        set_off("svelte-ls", &a, true).unwrap();
        assert_eq!((is_off("svelte-ls", &a), is_off("svelte-ls", &b)), (true, false));
        set_off("svelte-ls", &a, false).unwrap();
        assert!(!is_off("svelte-ls", &a));
    }

    /// (0.18.2) A project on another machine asks that machine; one with an older Tern, which installs by itself, is
    /// asked for nothing that could install before the person said yes here, tool by tool.
    #[test]
    fn an_older_machine_is_asked_for_nothing_that_installs_before_the_yes() {
        use crate::core::remote::{self, testkit, TEST_OLDER};
        let _g = testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = testkit::home("installs", "/usr/bin/false"); let root = remote::join(&home.id, &home.dir.to_string_lossy());
        // its Tern asks itself: its own list and question, and the request goes on (Settings' tools check is another call)
        assert_eq!(ask(&root, "list", json!({})).unwrap().as_array().map(Vec::len), Some(PARTS.len()));
        assert!(remote::call(&root, "tools", json!({})).unwrap().as_array().is_some_and(|t| t.iter().all(|t| t["size"].is_null())));
        assert_eq!((gate(&root, "duckdb"), gate("/here", "duckdb")), (Ok(()), Ok(())));
        *TEST_OLDER.lock().unwrap() = Some(home.id.clone());
        let e = gate(&root, "duckdb").unwrap_err(); assert_eq!(wanted(&e).map(|p| p.id), Some("duckdb"), "{e}");
        let cfg: crate::core::db::config::DbConn = serde_json::from_value(json!({"id": "d", "name": "d", "engine": "duckdb", "host": "x.duckdb"})).unwrap();
        assert_eq!(crate::core::db::ops::call_there(&root, &cfg, &crate::core::db::ops::DbOp::Connect).unwrap_err(), e, "the machine never hears of it");
        std::fs::create_dir_all(home.dir.join("p")).unwrap(); std::fs::write(home.dir.join("p/a.php"), "<?php\n").unwrap();
        let php = format!("{root}/p/a.php"); let format = || crate::core::files::formatters::format_there(&format!("{root}/p"), &php);
        if remote::call(&php, "formatter_here", json!({"root": format!("{root}/p"), "path": php})).is_ok_and(|v| v.is_null()) { assert_eq!(wanted(&format().unwrap_err()).map(|p| p.id), Some("pint")); }
        assert_eq!(gate(&root, "prettier"), Ok(()), "a general helper is no question there either");
        let q = ask(&root, "question", json!({"lang": "duckdb", "id": "duckdb"})).unwrap();
        assert_eq!((q["older"].as_bool(), q["parts"][0]["id"].as_str()), (Some(true), Some("duckdb")));
        assert_eq!(ask(&root, "question", json!({"lang": "php"})).unwrap()["parts"][0]["id"], "intelephense", "what that Tern would set up");
        ask(&root, "answer", json!({"lang": "duckdb", "answer": "yes", "ids": ["duckdb"]})).unwrap(); assert_eq!(gate(&root, "duckdb"), Ok(()));
        ask(&root, "answer", json!({"lang": "oracle", "answer": "never"})).unwrap();
        assert!(ask(&root, "question", json!({"lang": "oracle", "id": "oracle"})).unwrap().is_null() && gate(&root, "oracle").is_err() && !book().never.contains("oracle"), "never there; this machine still asks");
        assert_eq!((ask(&root, "allowed", json!({"group": "php"})), ask(&root, "allow", json!({"group": "php"})), ask(&root, "allowed", json!({"group": "php"}))), (Ok(json!(false)), Ok(json!(true)), Ok(json!(true))));
        assert_eq!(ask(&root, "remove", json!({"id": "gopls"})).unwrap_err(), OLDER);
        let l = ask(&root, "list", json!({})).unwrap(); let l = l.as_array().unwrap();
        assert!(l.iter().any(|r| r["lang"] == "go") && l.iter().all(|r| r["older"] == true && r["here"].is_null() && r["kind"] == "language"), "its helpers as it tells them: {l:?}");
        *TEST_OLDER.lock().unwrap() = None;
        let _ = std::fs::remove_dir_all(&home.dir);
    }

    /// No code downloads or installs a tool past this module. The compiler holds most of
    /// it (`http::download*`, `lsp_recipes::install` want a `Permit`); this looks for a new way
    /// around: a package manager or a downloader started from any other file. A place that only shows a command to the
    /// person, or runs the one they pressed in a terminal they see, is on the list with its reason.
    #[test]
    fn no_code_installs_past_the_gate() {
        const WAYS: &[&str] = &["npm install", "npm i ", "npx -y", "npx --yes", "pip install", "\"pip\", \"install\"", "pipx ", "uv tool install", "uvx ", "composer require", "\"global\", \"require\"", "component add", "\"component\", \"add\"", "go install", "cargo install", "brew install", "apt install", "apt-get", "curl -", "\"curl\"", "wget", "gem install", "\"install\", \"--prefix\"", "\"install\", module", "Permit {", "tern_itself()"];
        const KNOWN: &[(&str, &str)] = &[
            ("core/installs.rs", "the gate"),
            ("core/lsp_recipes.rs", "its package managers: `install` wants the Permit"),
            ("core/browser.rs", "part of turning the browser on a server on"),
            ("core/dap_adapters.rs", "recipes; the words of what to do by hand"),
            ("core/files/formatters.rs", "recipes"),
            ("core/update.rs", "Update Tern: the person's click"), ("core/server_svc.rs", "Tern Server's own update: asked for, or Settings' switch"),
            ("core/runtimes.rs", "the command of a button, run in a terminal tab the person sees"),
            ("core/packages.rs", "the project's own package manager, in a terminal tab the person sees"),
            ("core/runnables.rs", "Create virtualenv: a button, in a terminal tab"),
            ("core/tools.rs", "the command that is shown"), ("core/files/run.rs", "the words that are shown"),
            ("core/claude_health.rs", "Install Claude Code: a button, in a terminal tab"),
            ("core/claude_update.rs", "Update Claude Code: a button, in a terminal tab"),
            ("core/github.rs", "a codespace the person makes for Tern"), ("core/codespaces.rs", "the same"),
            ("core/serversetup.rs", "Install Tern Server: a button, in a terminal tab"),
            ("core/server.rs", "the words of `tern-server help`"),
            ("core/db/mcp.rs", "the words Claude reads"), ("core/remote/host.rs", "the words that are shown"), ("core/remote/mcpentry.rs", "reads an MCP server's command the person pasted"),
            ("core/tasks.rs", "runs a project's own program"),
            ("ui/agents2.rs", "a field's example"), ("ui/chat/admin.rs", "a field's example"),
        ];
        fn walk(d: &Path, out: &mut Vec<PathBuf>) { for e in std::fs::read_dir(d).unwrap().flatten() { let p = e.path(); if p.is_dir() { walk(&p, out) } else if p.extension().is_some_and(|x| x == "rs") { out.push(p) } } }
        let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src"); let mut files = vec![]; walk(&src, &mut files);
        let mut bad = vec![];
        for f in files {
            let rel = f.strip_prefix(&src).unwrap().to_string_lossy().to_string();
            if rel.starts_with("uitests") || rel == "uitour.rs" || KNOWN.iter().any(|k| k.0 == rel) { continue }
            let text = std::fs::read_to_string(&f).unwrap();
            // (a file's tests come last)
            let code = text.split("#[cfg(test)]\nmod ").next().unwrap();
            for (n, l) in code.lines().enumerate() { if !l.trim_start().starts_with("//") { if let Some(w) = WAYS.iter().find(|w| l.contains(**w)) { bad.push(format!("src/{rel}:{}: {w}", n + 1)); } } }
        }
        assert!(bad.is_empty(), "these install or download a tool past core/installs.rs:\n{}", bad.join("\n"));
    }
    /// Cancel is Cancel, whatever the download says about it, and takes the yes back (after a restart it is asked, not set
    /// up by itself); a project that closed does not. Without a network the person reads why, not a program's own pages.
    #[test]
    fn cancel_takes_the_yes_back_and_no_network_is_said_plainly() {
        let slow = || -> Work { Box::new(|_, c, _| { while !c.load(Ordering::Relaxed) { std::thread::sleep(std::time::Duration::from_millis(5)); } Err("Could not download PHPantom: cancelled".into()) }) };
        let ended = |id: &str| { while state(id).state == "running" { std::thread::sleep(std::time::Duration::from_millis(5)); } state(id).error.unwrap_or_default() };
        allow(&["phpantom", "pyrefly"]).unwrap();
        start_with("phpantom", slow()).unwrap(); cancel("phpantom", true); assert_eq!(ended("phpantom"), "Cancelled"); assert!(!allowed("phpantom"));
        start_with("pyrefly", slow()).unwrap(); cancel("pyrefly", false); assert_eq!(ended("pyrefly"), "Cancelled"); assert!(allowed("pyrefly"));
        for (e, host) in [("npm install: code ENOTFOUND\nrequest to https://registry.npmjs.org/intelephense failed, reason: getaddrinfo ENOTFOUND registry.npmjs.org", "registry.npmjs.org"),
            ("python -m pip install: NameResolutionError(\"HTTPSConnection(host='pypi.org', port=443): Failed to resolve 'pypi.org'\")", "pypi.org"),
            ("go install: golang.org/x/tools/gopls@v0.25.0: Get \"https://proxy.golang.org/x\": dial tcp: lookup proxy.golang.org: no such host", "proxy.golang.org"),
            ("Could not download PHPantom: error sending request for url (https://github.com/a/b.tar.gz): client error (Connect): dns error: failed to lookup address information", "github.com")] {
            assert_eq!(in_plain_words("X", e.into()), format!("X could not be downloaded: no connection to {host}. Check the network, then try again"));
        }
        assert_eq!(in_plain_words("X", "npm install: code EACCES".into()), "npm install: code EACCES");
    }
    /// By hand: the real installs, step by step, as the window asks for them (`host_call`), into a home of the run:
    /// `HOME=… TERN_SERVERS_DIR=… TERN_INSTALLS_FILE=… TERN_REAL_INSTALLS=steps.json cargo test -- --ignored real_installs`.
    /// More steps: `wait` (id, until it is not running), `sleep` (ms), `bring` (what comes by itself; `path`: programs' folders).
    #[test] #[ignore]
    fn real_installs_step_by_step() {
        let Ok(f) = std::env::var("TERN_REAL_INSTALLS") else { return };
        assert!(std::env::var_os("TERN_INSTALLS_FILE").is_some() && std::env::var_os("TERN_SERVERS_DIR").is_some(), "never the person's own folder");
        let steps: Vec<Value> = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap(); let mut out = vec![];
        let waited = |id: &str| { let (mut s, mut steps) = (state(id), Vec::<String>::new()); while s.state == "running" { if steps.last() != Some(&s.step) { steps.push(s.step.clone()); } std::thread::sleep(std::time::Duration::from_millis(50)); s = state(id); } let n = steps.len(); if n > 6 { steps.drain(3..n - 3); } json!({"state": s, "steps": steps}) };
        for a in steps {
            let at = std::time::Instant::now();
            let r = match a["do"].as_str().unwrap_or("") {
                "wait" => waited(a["id"].as_str().unwrap()),
                "sleep" => { std::thread::sleep(std::time::Duration::from_millis(a["ms"].as_u64().unwrap())); Value::Null }
                "bring" => {
                    let path = a["path"].as_str().map_or_else(lsp_recipes::login_path, str::to_string);
                    let due = general_due(&book(), &[], &path, &version_here); let mut cancelled = BTreeSet::new(); let said = std::cell::RefCell::new(vec![]);
                    let next = bring_round(&due, lsp_recipes::runtime_ok(&lsp_recipes::NODE, "", &path).is_ok(), &mut cancelled, &|id| { let mut s = start(id, "")?; while s.state == "running" { std::thread::sleep(std::time::Duration::from_millis(50)); s = state(id); } said.borrow_mut().push(json!(s)); s.error.map_or(Ok(()), Err) });
                    json!({"due": due, "again_in": next.map(|d| d.as_secs()), "set_up": said.into_inner()})
                }
                _ => host_call(&a).unwrap_or_else(|e| json!({"error": e})),
            };
            out.push(json!({"step": a, "ms": at.elapsed().as_millis() as u64, "answer": r})); std::fs::write(format!("{f}.out"), serde_json::to_vec_pretty(&out).unwrap()).unwrap();
        }
    }
}
