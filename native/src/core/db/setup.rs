//! (0.15.0) What a database type needs on the machine that opens its connections before the first one: DuckDB's
//! engine (downloaded the first time, core/db/duckget.rs), Oracle's Instant Client on macOS (core/db/ora.rs); the
//! other types need nothing. One set-up per type and machine runs at a time, on a thread of its own, never on the
//! window's: its steps ("Downloading DuckDB… 12 of 26 MB") are what the connection shows while it waits, on any device,
//! because the machine that opens the connection is the one that sets it up (a Tern Server downloads it there).
use super::config::Engine;
use crate::core::lsp_recipes::InstallState;
use std::collections::HashMap;
use std::sync::Mutex;

/// A set-up's state, and whether its failure was said already (the next ask starts it again).
struct Job { st: InstallState, said: bool }
/// The set-ups of this machine, by what they set up (a type's name; the tests' own names).
static JOBS: Mutex<Option<HashMap<String, Job>>> = Mutex::new(None);
fn set(key: &str, f: impl FnOnce(&mut InstallState)) { if let Some(j) = JOBS.lock().unwrap_or_else(|p| p.into_inner()).get_or_insert_with(HashMap::new).get_mut(key) { f(&mut j.st); } }
/// What a set-up is: its key and words, whether it is done here, and how it is done (blocking, saying each step).
struct What<'a> { key: &'a str, label: &'a str, ready: fn() -> bool, install: fn(&dyn Fn(&str)) -> Result<(), String> }
fn what(e: Engine) -> Option<What<'static>> {
    match e {
        Engine::Duckdb => Some(What { key: "duckdb", label: "DuckDB", ready: super::duckget::installed, install: super::duckget::install }),
        Engine::Oracle => Some(What { key: "oracle", label: "Oracle Instant Client", ready: super::ora::client_ready, install: super::ora::install }),
        _ => None,
    }
}

/// Where the type's set-up stands on this machine: None when it needs nothing (ready); else its state, started when
/// it was not running. A failure is said once, as an error in plain words; the next ask starts it again (Try again).
pub fn progress(e: Engine) -> Result<Option<InstallState>, String> { match what(e) { Some(w) => progress_with(&w), None => Ok(None) } }
fn progress_with(w: &What) -> Result<Option<InstallState>, String> {
    let mut g = JOBS.lock().unwrap_or_else(|p| p.into_inner()); let m = g.get_or_insert_with(HashMap::new);
    if let Some(j) = m.get_mut(w.key) {
        match j.st.state.as_str() {
            "running" => return Ok(Some(j.st.clone())),
            "failed" if !j.said => { j.said = true; return Err(j.st.error.clone().unwrap_or_else(|| format!("{} could not be set up", w.label))) }
            _ => {}
        }
    }
    if (w.ready)() { m.remove(w.key); return Ok(None) }
    let st = InstallState { group: w.key.into(), label: w.label.into(), state: "running".into(), step: format!("Setting up {}…", w.label), error: None };
    m.insert(w.key.to_string(), Job { st: st.clone(), said: false });
    drop(g);
    let (key, install) = (w.key.to_string(), w.install);
    std::thread::Builder::new().name("tern-db-setup".into()).spawn(move || {
        let r = install(&|s| set(&key, |st| st.step = s.to_string()));
        set(&key, |st| match r { Ok(()) => { st.state = "done".into(); st.step = format!("{} is set up", st.label); } Err(x) => { st.state = "failed".into(); st.error = Some(x); } });
    }).map_err(|x| x.to_string())?;
    Ok(Some(st))
}

/// Wait until the type is set up here (started when needed): what opens a connection itself (Claude's tools, a
/// console's first statement) waits for it, at most `WAIT` (another machine's answer must come within 30 s), then
/// says how far it is.
pub fn wait(e: Engine) -> Result<(), String> { match what(e) { Some(w) => wait_with(&w, WAIT), None => Ok(()) } }
const WAIT: std::time::Duration = std::time::Duration::from_secs(25);
fn wait_with(w: &What, most: std::time::Duration) -> Result<(), String> {
    let t0 = std::time::Instant::now();
    loop {
        match progress_with(w)? {
            None => return Ok(()),
            Some(s) if t0.elapsed() >= most => return Err(format!("{} (it opens when that is done: try again in a moment)", s.step.trim_end_matches('…'))),
            Some(_) => std::thread::sleep(std::time::Duration::from_millis(200)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};
    // each test its own set-ups (by their own keys, never a real type's), and its own made-up "installed" flag
    static DONE: AtomicU32 = AtomicU32::new(0);
    static TRIES: AtomicU32 = AtomicU32::new(0);

    /// A type that needs a set-up: running (its steps said) until done, then ready; nothing to set up is ready at once.
    #[test]
    fn a_setup_runs_once_says_its_steps_and_then_is_ready() {
        let w = What { key: "test-once", label: "X", ready: || DONE.load(Ordering::SeqCst) == 2,
            install: |step| { step("Downloading X… 1 of 2 MB"); DONE.store(1, Ordering::SeqCst); std::thread::sleep(std::time::Duration::from_millis(300)); DONE.store(2, Ordering::SeqCst); Ok(()) } };
        let first = progress_with(&w).unwrap().expect("started");
        assert_eq!((first.state.as_str(), first.step.as_str()), ("running", "Setting up X…"));
        std::thread::sleep(std::time::Duration::from_millis(100));
        let again = progress_with(&w).unwrap().expect("still running, not started twice");
        assert_eq!(again.step, "Downloading X… 1 of 2 MB");
        wait_with(&w, std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(progress_with(&w).unwrap(), None, "set up: nothing more");
        assert_eq!(progress(Engine::Postgres).unwrap(), None, "a type that needs nothing");
        assert!(wait(Engine::Sqlite).is_ok());
    }

    /// A failure is said once, in plain words; the next ask starts again (never by itself); a wait that runs out says
    /// how far it is.
    #[test]
    fn a_failed_setup_is_said_once_then_tried_again() {
        let w = What { key: "test-fail", label: "Y", ready: || false,
            install: |step| { step("Downloading Y…"); TRIES.fetch_add(1, Ordering::SeqCst); Err("Could not download Y: no network".to_string()) } };
        let e = wait_with(&w, std::time::Duration::from_secs(10)).unwrap_err();
        assert_eq!((e.as_str(), TRIES.load(Ordering::SeqCst)), ("Could not download Y: no network", 1));
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert_eq!(TRIES.load(Ordering::SeqCst), 1, "not tried again by itself");
        // asked again: started again, and its failure said again
        assert_eq!(progress_with(&w).unwrap().unwrap().state, "running");
        let t0 = std::time::Instant::now();
        while TRIES.load(Ordering::SeqCst) < 2 && t0.elapsed().as_secs() < 10 { std::thread::sleep(std::time::Duration::from_millis(20)); }
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert!(progress_with(&w).is_err());
        // a wait that runs out: how far it is, and that it opens when done
        let slow = What { key: "test-slow", label: "Z", ready: || false, install: |step| { step("Downloading Z… 3 of 9 MB"); std::thread::sleep(std::time::Duration::from_secs(2)); Ok(()) } };
        let e = wait_with(&slow, std::time::Duration::from_millis(500)).unwrap_err();
        assert!(e.starts_with("Downloading Z… 3 of 9 MB (it opens when"), "{e}");
    }
}
