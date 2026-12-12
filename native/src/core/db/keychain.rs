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
    #[cfg(not(target_os = "macos"))] { return file_set(id, Some(password)) }
    // -U: update when it is there already; the password goes on stdin (never on a command line others can see)
    #[cfg(target_os = "macos")] let mut c = Command::new("/usr/bin/security").args(["add-generic-password", "-U", "-s", SERVICE, "-a", id, "-w"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")] { use std::io::Write; let mut si = c.stdin.take().ok_or("no stdin")?; si.write_all(format!("{password}\n{password}\n").as_bytes()).map_err(|e| e.to_string())?; }
    #[cfg(target_os = "macos")] { let o = c.wait_with_output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err(format!("Could not save the password in the Keychain: {}", String::from_utf8_lossy(&o.stderr).trim())) } }
}
pub fn get(id: &str) -> Option<String> {
    if mem() { return MEM.lock().unwrap().as_ref().and_then(|m| m.get(id).cloned()) }
    #[cfg(not(target_os = "macos"))] { return file_all().get(id).cloned() }
    #[allow(unreachable_code)]
    let o = Command::new("/usr/bin/security").args(["find-generic-password", "-s", SERVICE, "-a", id, "-w"]).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim_end_matches('\n').to_string())
}
pub fn remove(id: &str) { if mem() { if let Some(m) = MEM.lock().unwrap().as_mut() { m.remove(id); } return } #[cfg(not(target_os = "macos"))] { let _ = file_set(id, None); return } #[allow(unreachable_code)] let _ = Command::new("/usr/bin/security").args(["delete-generic-password", "-s", SERVICE, "-a", id]).stdout(Stdio::null()).stderr(Stdio::null()).status(); }

/// Linux has no Keychain: passwords are kept in one file only this user can read (~/.tern/native/secrets.json,
/// mode 600; its folder 700), never in Tern's state or a project.
#[cfg(not(target_os = "macos"))]
fn secrets_path() -> std::path::PathBuf { crate::core::store::state_path().parent().map(|p| p.join("secrets.json")).unwrap_or_else(|| "secrets.json".into()) }
#[cfg(not(target_os = "macos"))]
fn file_all() -> std::collections::HashMap<String, String> { std::fs::read_to_string(secrets_path()).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
#[cfg(not(target_os = "macos"))]
fn file_set(id: &str, password: Option<&str>) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let mut all = file_all();
    match password { Some(p) => { all.insert(id.to_string(), p.to_string()); } None => { all.remove(id); } }
    let path = secrets_path();
    if let Some(d) = path.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)); }
    let tmp = path.with_extension("tmp");
    { use std::io::Write; let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?; f.write_all(serde_json::to_string(&all).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())?; }
    std::fs::rename(&tmp, &path).map_err(|e| format!("Could not save the password: {e}"))
}
