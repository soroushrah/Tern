//! This Mac's engine (0.8.0): the projects on this Mac get what a Tern Server gives its projects (a task planned,
//! worked on in its own copy, checked and reviewed; automations; connectors) from the same code, not a second copy in
//! the window.
//!
//! It is Tern Server itself (`Tern --server run`), started by the window as a hidden process with its own folder
//! (`<state>/engine`), its own ID, reachable only from this Mac (UDP on 127.0.0.1, no relays, no lookup), and with one
//! device let in: this Mac's Tern, as its owner. Claude runs there with this Mac's own Claude login, as in a chat.
//!
//! It keeps going when Tern is closed while it has work (a run, an automation that is On) and stops by itself when it
//! has none for a while. When Tern was updated it is restarted on the new version as soon as nothing runs in it.
use std::path::PathBuf;

/// The UDP port it listens on (127.0.0.1 only), and the TCP port its webhooks come in on (127.0.0.1 only: a tunnel
/// brings them from outside).
pub const PORT: u16 = 47488;
pub const HOOK_PORT: u16 = 47489;
/// Set in its environment: the server is this Mac's engine (loopback only, stops when it has nothing to do).
pub const ENV: &str = "TERN_LOCAL_ENGINE";
/// Without a window, work or an automation that is On for this long: it stops.
pub const IDLE_MS: u64 = 10 * 60 * 1000;

/// Its folder (next to the window's state; tests: a folder of their own).
pub fn dir() -> PathBuf {
    if let Ok(d) = std::env::var("TERN_ENGINE_DIR") { return PathBuf::from(d) }
    crate::core::store::state_path().parent().map(|p| p.join("engine")).unwrap_or_else(|| PathBuf::from("engine"))
}
fn remote_dir(d: &std::path::Path) -> PathBuf { d.join("remote") }
/// Running as this Mac's engine (in the server process).
pub fn is_engine_process() -> bool { std::env::var(ENV).is_ok() }

/// Its ID (its key is made the first time, a 600 file in its folder).
pub fn id_in(d: &std::path::Path) -> String { super::auth::secret_key_in(&remote_dir(d)).public().to_string() }
#[cfg(not(test))] static ID: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
// tests run side by side: a test's stand-in engine is only that test's (its thread)
#[cfg(test)] thread_local! { static ID: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) }; }
#[cfg(not(test))] fn get() -> Option<String> { ID.lock().unwrap().clone() }
#[cfg(test)] fn get() -> Option<String> { ID.with(|c| c.borrow().clone()) }
/// This Mac's engine's ID, once the window set it up (None before, and in a window that does not run one).
pub fn id() -> Option<String> { get() }
/// The machine ID is this Mac's engine.
pub fn is_engine(machine: &str) -> bool { get().as_deref() == Some(machine) }
/// A path on this Mac's engine (`tern://<engine>/…`).
pub fn is_engine_path(path: &str) -> bool { super::split(path).is_some_and(|(i, _)| is_engine(i)) }
/// Use this machine as this Mac's engine (tests: a stand-in server; the window: the one it started).
#[cfg(not(test))] pub fn set_id(id: Option<String>) { *ID.lock().unwrap() = id; }
#[cfg(test)] pub fn set_id(id: Option<String>) { ID.with(|c| *c.borrow_mut() = id); }

/// Get its folder ready: its ID, its settings (loopback, no relays, its ports), this Mac's Tern let in as its owner.
/// Returns its ID. `me` is this window's own ID.
pub fn prepare(d: &std::path::Path, me: &str) -> Result<String, String> {
    std::fs::create_dir_all(remote_dir(d)).map_err(|e| e.to_string())?;
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)); let _ = std::fs::set_permissions(remote_dir(d), std::fs::Permissions::from_mode(0o700)); }
    let id = id_in(d);
    let cfg = d.join("server.json");
    let mut v: serde_json::Value = std::fs::read(&cfg).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| serde_json::json!({}));
    v["port"] = PORT.into(); v["hook_port"] = HOOK_PORT.into(); v["relays"] = false.into(); v["lan"] = false.into(); v["auto_update"] = false.into(); v["name"] = "This Mac".into();
    super::auth::write_private(&cfg, &serde_json::to_string_pretty(&v).unwrap_or_default());
    // only this Mac's Tern comes in, as its owner: each of its windows has an ID of its own, listed in a file of the
    // engine's folder (0600, in a 0700 folder); a device paired by hand is not kept: nobody else is meant to
    let wf = d.join("windows");
    let mut wins: Vec<String> = std::fs::read_to_string(&wf).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    if !wins.iter().any(|w| w == me) { wins.push(me.to_string()); super::auth::write_private(&wf, &format!("{}\n", wins.join("\n"))); }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    super::auth::HostCfg::edit_in(&remote_dir(d), |c| {
        c.trusted.retain(|t| wins.contains(&t.id));
        if !c.trusted.iter().any(|t| t.id == me) { c.trust(me, "Tern on this Mac", now); }
        for t in c.trusted.iter_mut() { t.role = "owner".into(); }
        c.enabled = true; c.server = true;
    });
    Ok(id)
}

/// It runs: it holds the lock on its server.lock while it serves (a pid file left by one that crashed, or a number
/// given to another program after a reboot, never counts).
fn alive_in(d: &std::path::Path) -> bool {
    use std::os::unix::io::AsRawFd;
    let Ok(f) = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(d.join("server.lock")) else { return false };
    let free = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0;
    if free { unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_UN); } }
    !free
}
/// The version it runs (it writes it when it starts).
pub fn version_in(d: &std::path::Path) -> String { std::fs::read_to_string(d.join("version")).unwrap_or_default().trim().to_string() }
/// Asked to restart on the new version once nothing runs in it (Tern was updated).
pub fn restart_file(d: &std::path::Path) -> PathBuf { d.join("restart-wanted") }

/// Used once (a New task or an automation of a project on this Mac): from then on the window starts it with Tern.
/// Never used: it never starts (Tern stays as light as before for someone who does not use them).
pub fn used_in(d: &std::path::Path) -> bool { d.join("used").exists() }
pub fn mark_used_in(d: &std::path::Path) { let _ = std::fs::create_dir_all(d); let _ = std::fs::write(d.join("used"), ""); }
/// It runs now (its pid file names a live process).
pub fn running_in(d: &std::path::Path) -> bool { alive_in(d) }
/// Wait (up to `secs`) until this window is connected to it and it answers the new engine's calls.
pub fn wait_ready(id: &str, secs: u64) -> bool {
    for _ in 0..secs * 5 { if super::link(id).ok().is_some_and(|l| l.state().online() && l.has("agents2")) { return true } std::thread::sleep(std::time::Duration::from_millis(200)); }
    false
}
/// (0.10.0) "Run this Mac's tasks in the background" Off, away from the window: reach the engine (it may still be starting, or its link just dropped), pause its
/// automations, stop every session it runs for these projects of this Mac, then let it go. Tried for a minute and a half.
pub fn off_now(id: &str, roots: &[String]) -> Result<usize, String> {
    let root = super::join(id, "/");
    for _ in 0..3 {
        super::reconnect(id);
        // not running (it ended meanwhile): nothing goes on there
        if !wait_ready(id, 30) { if !running_in(&dir()) { super::disconnect(id); return Ok(0) } continue }
        if super::call(&root, "auto2_pause", serde_json::json!({ "on": true })).is_err() { continue }
        let mut stopped = 0;
        for r in roots {
            let Ok(v) = super::call(&root, "sessions", serde_json::json!({ "root": r })) else { continue };
            for e in v.as_array().into_iter().flatten().filter(|e| e["running"] == true) {
                let Some(sid) = e["sid"].as_str() else { continue };
                // the window's own join of it ends too (a next message starts it here, not there)
                super::session_stop(sid);
                if let Ok(l) = super::link(id) { super::rt().block_on(l.stop(sid)); stopped += 1; }
            }
        }
        super::disconnect(id);
        return Ok(stopped)
    }
    super::disconnect(id);
    Err("Tern's engine on this Mac did not answer: its automations may still run. Turn background tasks On, then Off again.".into())
}

/// The window: make sure this Mac's engine runs (started if not; restarted on this version once it is idle if it runs
/// an older one), and that this window knows where to reach it. Quick when it runs already.
pub fn ensure() -> Result<String, String> {
    let d = dir();
    let me = super::my_id();
    let id = prepare(&d, &me)?;
    super::set_addr(&id, &format!("127.0.0.1:{PORT}"));
    set_id(Some(id.clone()));
    if !alive_in(&d) { let _ = std::fs::remove_file(restart_file(&d)); start(&d)?; }
    else if version_in(&d) != crate::core::update::current() { let _ = std::fs::write(restart_file(&d), crate::core::update::current()); }
    Ok(id)
}
/// Start it: this program as a server, in its own session (it keeps running when the window closes).
fn start(d: &std::path::Path) -> Result<(), String> {
    use std::os::unix::process::CommandExt;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut c = std::process::Command::new(exe);
    c.args([crate::core::server::FLAG, "run"]).env("TERN_SERVER_DIR", d).env(ENV, "1").env_remove("TERN_NATIVE_STATE")
        .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null());
    // the window's own identity seeds are not the engine's
    for (k, _) in std::env::vars().filter(|(k, _)| k.starts_with("TERN_SEED_") || k.starts_with("TERN_TRUST_") || k.starts_with("TERN_ID_")) { c.env_remove(k); }
    // why it could not start (a port taken, …) is kept in its folder
    match std::fs::OpenOptions::new().create(true).append(true).open(d.join("engine.err")) { Ok(f) => { c.stderr(f); } Err(_) => { c.stderr(std::process::Stdio::null()); } }
    unsafe { c.pre_exec(|| { libc::setsid(); Ok(()) }); }
    let mut child = c.spawn().map_err(|e| format!("Could not start this Mac's engine: {e}"))?;
    // waited for, so one that ends is not left as a zombie of the window
    std::thread::spawn(move || { let _ = child.wait(); });
    Ok(())
}

/// The engine (in the server process): whether it should stop now. `connected`: a window is connected; `busy`: work
/// runs; `autos_on`: an automation is On; `idle_since`: when it last had any of them.
pub fn should_stop(d: &std::path::Path, connected: bool, busy: bool, autos_on: bool, idle_since: u64, now: u64) -> Option<&'static str> {
    if busy { return None }
    if restart_file(d).exists() { return Some("restarting on the new version") }
    if connected || autos_on { return None }
    if now.saturating_sub(idle_since) >= IDLE_MS { return Some("nothing to do") }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tmp(n: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-engine-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); d }

    #[test]
    fn its_folder_lets_in_only_this_macs_tern_as_owner() {
        let d = tmp("prep");
        let id = prepare(&d, "mac-a").unwrap();
        assert_eq!(id, id_in(&d), "the same ID each time");
        // someone paired by hand: dropped; a second Tern window of this Mac (an ID of its own): let in too
        super::super::auth::HostCfg::edit_in(&remote_dir(&d), |c| { c.trust("stranger", "Stranger", 1); });
        prepare(&d, "mac-b").unwrap();
        // a window that connected is renamed to what it says it is: still let in
        super::super::auth::HostCfg::edit_in(&remote_dir(&d), |c| { c.trust("mac-a", "Soroush's MacBook", 2); });
        prepare(&d, "mac-b").unwrap();
        let c = super::super::auth::HostCfg::load_in(&remote_dir(&d));
        let ids: Vec<(String, String)> = c.trusted.iter().map(|t| (t.id.clone(), t.role.clone())).collect();
        assert_eq!(ids, vec![("mac-a".to_string(), "owner".to_string()), ("mac-b".to_string(), "owner".to_string())]);
        assert!(c.enabled && c.server);
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(d.join("server.json")).unwrap()).unwrap();
        assert_eq!((v["port"].as_u64(), v["relays"].as_bool(), v["lan"].as_bool(), v["hook_port"].as_u64()), (Some(PORT as u64), Some(false), Some(false), Some(HOOK_PORT as u64)));
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
        assert_eq!(std::fs::metadata(d.join("server.json")).unwrap().permissions().mode() & 0o777, 0o600);
    }
    #[test]
    fn it_stops_only_with_nothing_to_do() {
        let d = tmp("stop"); std::fs::create_dir_all(&d).unwrap();
        let t0 = 1_000_000;
        assert_eq!(should_stop(&d, false, false, false, t0, t0 + IDLE_MS - 1), None, "not before the idle time");
        assert_eq!(should_stop(&d, false, false, false, t0, t0 + IDLE_MS), Some("nothing to do"));
        assert_eq!(should_stop(&d, true, false, false, t0, t0 + IDLE_MS * 9), None, "a window is connected");
        assert_eq!(should_stop(&d, false, false, true, t0, t0 + IDLE_MS * 9), None, "an automation is On");
        assert_eq!(should_stop(&d, false, true, false, t0, t0 + IDLE_MS * 9), None, "work runs");
        std::fs::write(restart_file(&d), "9.9.9").unwrap();
        assert_eq!(should_stop(&d, true, false, true, t0, t0), Some("restarting on the new version"), "a new version: as soon as nothing runs");
        assert_eq!(should_stop(&d, true, true, true, t0, t0), None, "never while work runs");
    }
}
