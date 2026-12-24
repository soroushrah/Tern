//! (0.15.0) What a database type needs on the machine that opens its connections before the first one: DuckDB's
//! engine (core/db/duckget.rs), Oracle's Instant Client on macOS (core/db/ora.rs); the other types need nothing.
//! (0.18.2) It is set up through core/installs.rs, when the person takes the offer on that machine: without it a connection
//! says what is missing (`installs::wanted` finds the tool in those words, and the window offers Install). Its steps
//! ("Downloading DuckDB… 12 of 26 MB") are what the connection shows while it waits, on any device.
use super::config::Engine;
use crate::core::installs;
use crate::core::lsp_recipes::InstallState;

/// What a type needs: the tool, and whether it is here.
#[derive(Clone, Copy)]
struct What { id: &'static str, ready: fn() -> bool }
fn what(e: Engine) -> Option<What> {
    match e {
        Engine::Duckdb => Some(What { id: "duckdb", ready: super::duckget::installed }),
        Engine::Oracle => Some(What { id: "oracle", ready: super::ora::client_ready }),
        _ => None,
    }
}

/// The tool a type needs on the machine that opens it (core/installs.rs).
pub fn needs(e: Engine) -> Option<&'static str> { what(e).map(|w| w.id) }
/// Where the type's set-up stands on this machine: None when it needs nothing (ready); its state while it is set up
/// (started when the person said yes to it and it is not here); else an error in plain words: not installed, or why
/// the last set-up failed.
pub fn progress(e: Engine) -> Result<Option<InstallState>, String> { match what(e) { Some(w) => progress_with(w), None => Ok(None) } }
fn progress_with(w: What) -> Result<Option<InstallState>, String> {
    let st = installs::state(w.id);
    match st.state.as_str() { "running" => return Ok(Some(st)), "failed" if !(w.ready)() && !installs::said(w.id) => return Err(st.error.unwrap_or_else(|| format!("{} could not be set up", st.label))), _ => {} }
    if (w.ready)() { return Ok(None) }
    installs::start(w.id, "").map(Some)
}

/// Wait until the type is set up here (started when needed): what opens a connection itself (Claude's tools, a
/// console's first statement) waits for it, at most `WAIT` (another machine's answer must come within 30 s), then
/// says how far it is.
pub fn wait(e: Engine) -> Result<(), String> { match what(e) { Some(w) => wait_with(w, WAIT), None => Ok(()) } }
const WAIT: std::time::Duration = std::time::Duration::from_secs(25);
fn wait_with(w: What, most: std::time::Duration) -> Result<(), String> {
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
    /// (0.18.2) A connection never downloads what it needs by itself: it says what is missing, and the window finds the
    /// tool in the words; types that need nothing open as before.
    #[test]
    fn a_connection_asks_before_it_downloads() {
        let w = What { id: "oracle", ready: || false };
        let e = progress_with(w).unwrap_err();
        assert!(e.starts_with("Oracle Instant Client is not installed on this machine (48 MB, from oracle.com)"), "{e}");
        assert_eq!(installs::wanted(&e).map(|p| p.id), Some("oracle"));
        assert_eq!(wait_with(w, std::time::Duration::from_secs(5)).unwrap_err(), e, "who waits hears it at once");
        assert_eq!(installs::state("oracle").state, "none", "nothing was started");
        // said yes to: it is set up, its steps said; a failure is said once, the next ask starts it again
        installs::allow(&["oracle"]).unwrap();
        installs::start_with("oracle", Box::new(|_, _, step| { step("Downloading… 1 of 48 MB"); std::thread::sleep(std::time::Duration::from_millis(300)); Err("Could not download it: no network".into()) })).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(100));
        assert_eq!(progress_with(w).unwrap().unwrap().step, "Downloading… 1 of 48 MB");
        assert_eq!(wait_with(w, std::time::Duration::from_secs(10)).unwrap_err(), "Could not download it: no network");
        assert!(installs::said("oracle"), "said once: the next ask starts it again");
        assert_eq!(progress(Engine::Postgres).unwrap(), None);
        assert!(wait(Engine::Sqlite).is_ok());
    }
}
