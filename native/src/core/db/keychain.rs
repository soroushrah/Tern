//! Database passwords in the macOS Keychain (never in Tern's files or the project): one item per connection,
//! service "Tern database", account = the connection's id.
use std::process::{Command, Stdio};

const SERVICE: &str = "Tern database";

/// UI tests (TERN_NO_ENGINE): passwords kept in memory, never in the Mac's Keychain.
static MEM: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);
fn mem() -> bool { std::env::var("TERN_NO_ENGINE").is_ok() }

pub fn set(id: &str, password: &str) -> Result<(), String> {
    if password.is_empty() { remove(id); return Ok(()) }
    if mem() { MEM.lock().unwrap().get_or_insert_with(Default::default).insert(id.into(), password.into()); return Ok(()) }
    // -U: update when it is there already; the password goes on stdin (never on a command line others can see)
    let mut c = Command::new("/usr/bin/security").args(["add-generic-password", "-U", "-s", SERVICE, "-a", id, "-w"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    { use std::io::Write; let mut si = c.stdin.take().ok_or("no stdin")?; si.write_all(format!("{password}\n{password}\n").as_bytes()).map_err(|e| e.to_string())?; }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(format!("Could not save the password in the Keychain: {}", String::from_utf8_lossy(&o.stderr).trim())) }
}
pub fn get(id: &str) -> Option<String> {
    if mem() { return MEM.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()) }
    let o = Command::new("/usr/bin/security").args(["find-generic-password", "-s", SERVICE, "-a", id, "-w"]).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim_end_matches('\n').to_string())
}
pub fn remove(id: &str) { if mem() { if let Some(m) = MEM.lock().unwrap().as_mut() { m.remove(id); } return } let _ = Command::new("/usr/bin/security").args(["delete-generic-password", "-s", SERVICE, "-a", id]).stdout(Stdio::null()).stderr(Stdio::null()).status(); }
