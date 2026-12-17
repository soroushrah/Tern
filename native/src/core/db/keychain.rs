//! Database passwords in the macOS Keychain (never in Tern's files or the project): one item per connection,
//! service "Tern database", account = the connection's id.
use std::process::{Command, Stdio};

const SERVICE: &str = "Tern database";

/// UI tests (TERN_NO_ENGINE): passwords kept in memory, never in the Mac's Keychain.
static MEM: std::sync::Mutex<Option<std::collections::HashMap<String, String>>> = std::sync::Mutex::new(None);
fn mem() -> bool { cfg!(test) || std::env::var("TERN_NO_ENGINE").is_ok() }

/// (0.11.3) Reads are kept (core::memo): a Keychain read runs a program, and screens ask while they draw. Tern's own
/// changes forget them at once; a change made outside Tern shows within 10 s.
static KEPT: crate::core::memo::Memo<Option<String>> = crate::core::memo::Memo::new();
/// The value is forgotten before the write and again after it (a read meanwhile is never kept: core::memo).
pub fn set(id: &str, password: &str) -> Result<(), String> { KEPT.forget(id); let r = set_now(id, password); KEPT.forget(id); r }
fn set_now(id: &str, password: &str) -> Result<(), String> {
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
    // Linux: the passwords file's own stamp (another window or a server's guests write it too)
    #[cfg(not(target_os = "macos"))] let st = crate::core::memo::stamp(&[secrets_path()]);
    #[cfg(target_os = "macos")] let st = String::new();
    KEPT.get(id, std::time::Duration::from_secs(10), &st, || read(id))
}
fn read(id: &str) -> Option<String> {
    #[cfg(not(target_os = "macos"))] { return file_all().get(id).cloned() }
    #[allow(unreachable_code)]
    let o = Command::new("/usr/bin/security").args(["find-generic-password", "-s", SERVICE, "-a", id, "-w"]).stderr(Stdio::null()).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim_end_matches('\n').to_string())
}
pub fn remove(id: &str) { KEPT.forget(id); remove_now(id); KEPT.forget(id); }
fn remove_now(id: &str) { if mem() { if let Some(m) = MEM.lock().unwrap().as_mut() { m.remove(id); } return } #[cfg(not(target_os = "macos"))] { let _ = file_set(id, None); return } #[allow(unreachable_code)] let _ = Command::new("/usr/bin/security").args(["delete-generic-password", "-s", SERVICE, "-a", id]).stdout(Stdio::null()).stderr(Stdio::null()).status(); }

/// Linux has no Keychain: passwords are kept in one file only this user can read (~/.tern/native/secrets.json,
/// mode 600; a folder Tern makes for it, 700), never in Tern's state or a project. Saves take turns (a lock in this
/// program and a file lock for others: a second window, a server's guests), each writes a temporary file of its own
/// and renames it into place; a file that cannot be read is kept aside, never replaced by an empty one.
#[cfg(not(target_os = "macos"))]
fn secrets_path() -> std::path::PathBuf { crate::core::store::state_path().parent().map(|p| p.join("secrets.json")).unwrap_or_else(|| "secrets.json".into()) }
#[cfg(not(target_os = "macos"))]
fn file_all() -> std::collections::HashMap<String, String> { read_all().unwrap_or_default() }
/// The passwords, or why they cannot be read (a missing file is none).
#[cfg(not(target_os = "macos"))]
fn read_all() -> Result<std::collections::HashMap<String, String>, String> {
    match std::fs::read_to_string(secrets_path()) {
        Ok(t) => serde_json::from_str(&t).map_err(|e| format!("the passwords file cannot be read ({e})")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(format!("the passwords file cannot be read ({e})")),
    }
}
#[cfg(not(target_os = "macos"))]
static SAVING: std::sync::Mutex<()> = std::sync::Mutex::new(());
#[cfg(not(target_os = "macos"))]
fn file_set(id: &str, password: Option<&str>) -> Result<(), String> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let _turn = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let path = secrets_path();
    if let Some(d) = path.parent() { if !d.exists() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; let _ = std::fs::set_permissions(d, std::fs::Permissions::from_mode(0o700)); } }
    // other programs (a second window, a server) take turns through a lock file beside it
    let lock = std::fs::OpenOptions::new().write(true).create(true).truncate(false).mode(0o600).open(path.with_extension("lock")).map_err(|e| e.to_string())?;
    lock.lock().map_err(|e| e.to_string())?;
    let mut all = match read_all() {
        Ok(m) => m,
        // unreadable: kept aside as it is (its passwords may still be recovered), then a new file
        Err(_) => { let aside = path.with_extension("json.unreadable"); let _ = std::fs::rename(&path, &aside); Default::default() }
    };
    match password { Some(p) => { all.insert(id.to_string(), p.to_string()); } None => { all.remove(id); } }
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = path.with_extension(format!("tmp-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let r = (|| {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&tmp).map_err(|e| e.to_string())?;
        f.write_all(serde_json::to_string(&all).unwrap_or_default().as_bytes()).map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())
    })();
    if r.is_err() { let _ = std::fs::remove_file(&tmp); }
    let _ = lock.unlock();
    r.map_err(|e| format!("Could not save the password: {e}"))
}
