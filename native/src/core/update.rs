//! Updates: the latest release is described by `latest.json` on the public releases repo.
//! Check → download the zip → verify (sha256, signature, bundle id, version) → swap the app after Tern quits → reopen.
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The latest release of the (public) Tern repo. TERN_UPDATE_FEED overrides it (tests, a local server).
pub const FEED: &str = "https://github.com/soroushrah/Tern/releases/latest/download/latest.json";
pub const PAGE: &str = "https://github.com/soroushrah/Tern/releases/latest";
pub const BUNDLE_ID: &str = "dev.tern.ide";

pub fn current() -> &'static str { env!("CARGO_PKG_VERSION") }
fn feed() -> String { std::env::var("TERN_UPDATE_FEED").unwrap_or_else(|_| FEED.to_string()) }

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct Latest {
    pub version: String,
    #[serde(default)] pub notes: String,
    /// the app, zipped with ditto (what the updater installs)
    pub zip: String,
    pub sha256: String,
    /// the installer, for a first install on another Mac
    #[serde(default)] pub pkg: Option<String>,
    #[serde(default)] pub date: Option<String>,
    /// the zip's size in bytes (for the progress bar; older releases leave it out)
    #[serde(default)] pub size: Option<u64>,
}

/// "0.1.10" > "0.1.9"; a leading "v" is ignored; a pre-release ("0.2.0-beta") sorts before its release.
pub fn newer(a: &str, b: &str) -> bool {
    let parse = |s: &str| { let s = s.trim().trim_start_matches('v'); let (core, pre) = s.split_once('-').map(|(c, p)| (c, Some(p))).unwrap_or((s, None));
        (core.split('.').map(|x| x.parse::<u64>().unwrap_or(0)).chain(std::iter::repeat(0)).take(3).collect::<Vec<_>>(), pre.is_none()) };
    parse(a) > parse(b)
}

fn curl(args: &[&str]) -> Result<Vec<u8>, String> {
    let o = Command::new("/usr/bin/curl").args(["-fsSL", "--connect-timeout", "10", "--retry", "2"]).args(args).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(o.stdout) } else { Err(String::from_utf8_lossy(&o.stderr).trim().to_string()) }
}

/// Is there a newer release? None = up to date. (Runs curl: call off the UI thread.)
pub fn check() -> Result<Option<Latest>, String> {
    let body = curl(&["--max-time", "20", &feed()])?;
    let l: Latest = serde_json::from_slice(&body).map_err(|e| format!("bad latest.json: {e}"))?;
    Ok(newer(&l.version, current()).then_some(l))
}

fn dir() -> PathBuf { PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".tern/updates") }
fn sha256(p: &Path) -> Result<String, String> {
    let o = Command::new("/usr/bin/shasum").args(["-a", "256"]).arg(p).output().map_err(|e| e.to_string())?;
    String::from_utf8_lossy(&o.stdout).split_whitespace().next().map(String::from).ok_or("shasum failed".into())
}
fn plist(app: &Path, key: &str) -> Option<String> {
    let o = Command::new("/usr/bin/defaults").arg("read").arg(app.join("Contents/Info.plist")).arg(key).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// How far the download is (the card shows it): bytes so far, total when known, bytes per second.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress { pub got: u64, pub total: Option<u64>, pub rate: f64 }
pub static PROGRESS: std::sync::Mutex<Option<Progress>> = std::sync::Mutex::new(None);
/// Tests that use PROGRESS take turns (the download test reads it, the card test fills it with sample numbers).
#[cfg(test)] pub static PROGRESS_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
static CHILD: std::sync::Mutex<Option<u32>> = std::sync::Mutex::new(None);
static CANCEL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Stop the download (Cancel, or Tern quitting). What was downloaded stays, so the next try continues from there.
pub fn cancel() {
    CANCEL.store(true, std::sync::atomic::Ordering::SeqCst);
    if let Some(pid) = CHILD.lock().unwrap().take() { let _ = Command::new("/bin/kill").arg("-9").arg(pid.to_string()).status(); }
}

/// The size of the file at `url`, following redirects (None when the server does not say).
fn remote_size(url: &str) -> Option<u64> {
    if url.starts_with("file://") { return std::fs::metadata(url.trim_start_matches("file://")).ok().map(|m| m.len()) }
    let o = Command::new("/usr/bin/curl").args(["-sIL", "--connect-timeout", "15", "--max-time", "30", url]).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").and_then(|v| v.trim().parse::<u64>().ok())).filter(|n| *n > 0).last()
}

/// A download left running by an earlier Tern (it was quit mid-download) would write into the same file: stop it.
fn stop_stale(pid_file: &Path) {
    let Ok(pid) = std::fs::read_to_string(pid_file) else { return };
    let pid = pid.trim();
    let cmd = Command::new("/bin/ps").args(["-o", "command=", "-p", pid]).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
    if cmd.contains("curl") && cmd.contains("Tern") { let _ = Command::new("/bin/kill").arg("-9").arg(pid).status(); }
    let _ = std::fs::remove_file(pid_file);
}

/// Download (continuing an earlier, partial download of the same version), showing progress, never on a clock:
/// it only gives up when nothing arrives for a minute, and tries again from where it stopped.
fn fetch(url: &str, part: &Path, total: Option<u64>) -> Result<(), String> {
    let pid_file = part.with_extension("pid");
    stop_stale(&pid_file);
    let size = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let mut last_err = String::new();
    for attempt in 0..8 {
        if CANCEL.load(std::sync::atomic::Ordering::SeqCst) { return Err("cancelled".into()) }
        if total.is_some_and(|t| size(part) >= t) { return Ok(()) } // already complete
        let mut child = Command::new("/usr/bin/curl").args(["-fL", "-sS", "--connect-timeout", "20", "--speed-limit", "512", "--speed-time", "60", "-C", "-", "-o"]).arg(part).arg(url)
            .stdout(std::process::Stdio::null()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
        *CHILD.lock().unwrap() = Some(child.id());
        let _ = std::fs::write(&pid_file, child.id().to_string());
        let (mut last, mut t_last, mut rate) = (size(part), std::time::Instant::now(), 0f64);
        let status = loop {
            if let Some(st) = child.try_wait().map_err(|e| e.to_string())? { break st }
            std::thread::sleep(std::time::Duration::from_millis(500));
            let got = size(part); let dt = t_last.elapsed().as_secs_f64();
            if dt >= 1.0 { let now = (got.saturating_sub(last)) as f64 / dt; rate = if rate == 0.0 { now } else { rate * 0.7 + now * 0.3 }; last = got; t_last = std::time::Instant::now(); }
            *PROGRESS.lock().unwrap() = Some(Progress { got, total, rate });
        };
        *CHILD.lock().unwrap() = None; let _ = std::fs::remove_file(&pid_file);
        *PROGRESS.lock().unwrap() = Some(Progress { got: size(part), total, rate: 0.0 });
        if status.success() { return Ok(()) }
        if CANCEL.load(std::sync::atomic::Ordering::SeqCst) { return Err("cancelled".into()) }
        let mut err = String::new(); if let Some(mut e) = child.stderr.take() { use std::io::Read; let _ = e.read_to_string(&mut err); }
        last_err = err.trim().lines().last().unwrap_or("the download stopped").to_string();
        // 33/36: the server cannot continue this file: start it again
        if matches!(status.code(), Some(33) | Some(36)) { let _ = std::fs::remove_file(part); }
        std::thread::sleep(std::time::Duration::from_secs(if attempt < 2 { 2 } else { 6 }));
    }
    Err(format!("the download keeps stopping ({last_err}); check the connection and try again"))
}

/// Download and check the new app. Returns the unpacked Tern.app, ready to swap in.
pub fn download(l: &Latest) -> Result<PathBuf, String> {
    CANCEL.store(false, std::sync::atomic::Ordering::SeqCst);
    let d = dir().join(&l.version); std::fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    let (part, zip) = (d.join("Tern.zip.part"), d.join("Tern.zip"));
    let total = l.size.or_else(|| remote_size(&l.zip));
    *PROGRESS.lock().unwrap() = Some(Progress { got: std::fs::metadata(&part).map(|m| m.len()).unwrap_or(0), total, rate: 0.0 });
    fetch(&l.zip, &part, total)?;
    let got = sha256(&part)?;
    if !got.eq_ignore_ascii_case(l.sha256.trim()) { let _ = std::fs::remove_file(&part); return Err(format!("the download is damaged (checksum {got} ≠ {}); try again to download it fresh", l.sha256)) }
    std::fs::rename(&part, &zip).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(d.join("Tern.app"));
    let st = Command::new("/usr/bin/ditto").args(["-x", "-k"]).arg(&zip).arg(&d).status().map_err(|e| e.to_string())?;
    if !st.success() { return Err("could not unpack the update".into()) }
    let app = d.join("Tern.app");
    if !app.join("Contents/MacOS/Tern").exists() { return Err("the update has no Tern.app inside".into()) }
    if plist(&app, "CFBundleIdentifier").as_deref() != Some(BUNDLE_ID) { return Err("the update is not Tern (bundle id)".into()) }
    if plist(&app, "CFBundleShortVersionString").as_deref() != Some(l.version.trim_start_matches('v')) { return Err("the update's version does not match the release".into()) }
    let ok = Command::new("/usr/bin/codesign").args(["--verify", "--deep"]).arg(&app).status().map(|s| s.success()).unwrap_or(false);
    if !ok { return Err("the update's signature does not verify".into()) }
    let _ = Command::new("/usr/bin/xattr").args(["-dr", "com.apple.quarantine"]).arg(&app).status();
    Ok(app)
}

/// The running app bundle (None when run from `cargo run`: then updating is not possible).
pub fn running_app() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?.canonicalize().ok()?;
    let app = exe.parent()?.parent()?.parent()?.to_path_buf();
    (app.extension().is_some_and(|e| e == "app") && exe.parent()?.ends_with("Contents/MacOS")).then_some(app)
}

/// Can this user replace the app without a password? (The installer gives the app to the user.)
pub fn writable(app: &Path) -> bool {
    let w = |p: &Path| Command::new("/bin/test").arg("-w").arg(p).status().map(|s| s.success()).unwrap_or(false);
    app.parent().is_some_and(w) && w(app) && w(&app.join("Contents"))
}

/// One-time: an app installed by an older installer belongs to root. Ask for the password once and give it to the user.
pub fn take_ownership(app: &Path) -> Result<(), String> {
    let user = std::env::var("USER").unwrap_or_default();
    if user.is_empty() || user.contains(['"', '\'', '\\']) { return Err("unknown user".into()) }
    let p = app.to_string_lossy().replace('\'', "");
    let script = format!("do shell script \"/usr/sbin/chown -R {user} '{p}'\" with administrator privileges with prompt \"Tern needs your password once so it can update itself.\"");
    let o = Command::new("/usr/bin/osascript").args(["-e", &script]).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(()) } else { Err("not allowed".into()) }
}

/// A test copy reopens with its own state and without Claude (never the real sessions).
fn keep_env() -> String {
    ["TERN_NATIVE_STATE", "TERN_NO_ENGINE", "TERN_UPDATE_FEED"].iter()
        .filter_map(|k| std::env::var(k).ok().map(|v| format!("--env {k}='{}' ", v.replace('\'', "'\\''")))).collect()
}

/// After this process exits: swap the new app in (keeping the old one until the new one is in place) and open it.
/// The caller saves everything and quits right after.
pub fn swap_after_exit(new_app: &Path, app: &Path) -> Result<(), String> {
    let q = |p: &Path| format!("'{}'", p.to_string_lossy().replace('\'', "'\\''"));
    let script = format!(r#"#!/bin/sh
while kill -0 {pid} 2>/dev/null; do sleep 0.2; done
OLD={app}.old-$$
mv {app} "$OLD" || {{ open {app}; exit 1; }}
if mv {new} {app}; then rm -rf "$OLD"; else mv "$OLD" {app}; fi
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -f {app} >/dev/null 2>&1
open -n {env}{app}
"#, pid = std::process::id(), app = q(app), new = q(new_app), env = keep_env());
    let f = dir().join("swap.sh");
    std::fs::write(&f, script).map_err(|e| e.to_string())?;
    // detached: it must outlive Tern
    Command::new("/usr/bin/nohup").arg("/bin/sh").arg(&f).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null())
        .spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn versions_compare_like_numbers() {
        assert!(newer("0.1.10", "0.1.9"));
        assert!(newer("v0.2.0", "0.1.99"));
        assert!(newer("1.0.0", "0.9"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.1.1"));
        assert!(newer("0.2.0", "0.2.0-beta") && !newer("0.2.0-beta", "0.2.0"));
    }

    /// The whole path against a local "release": a zip of a fake Tern.app with its latest.json. (The Mac app's updater;
    /// Tern Server on Linux gets its own in 0.6.2.)
    #[test]
    #[cfg(target_os = "macos")]
    fn check_download_and_verify_a_release() {
        let _turn = PROGRESS_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tmp = std::env::temp_dir().join(format!("tern-upd-{}", std::process::id())); let _ = std::fs::remove_dir_all(&tmp);
        let app = tmp.join("src/Tern.app"); std::fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
        std::fs::write(app.join("Contents/MacOS/Tern"), "#!/bin/sh\n").unwrap();
        let plist = |v: &str, id: &str| format!(r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>{id}</string><key>CFBundleShortVersionString</key><string>{v}</string><key>CFBundleExecutable</key><string>Tern</string></dict></plist>"#);
        std::fs::write(app.join("Contents/Info.plist"), plist("9.9.9", BUNDLE_ID)).unwrap();
        assert!(Command::new("codesign").args(["--force", "--deep", "-s", "-"]).arg(&app).status().unwrap().success());
        let zip = tmp.join("Tern-9.9.9.zip");
        assert!(Command::new("ditto").args(["-c", "-k", "--keepParent"]).arg(&app).arg(&zip).status().unwrap().success());
        let sum = sha256(&zip).unwrap();
        let feed = tmp.join("latest.json");
        let write_feed = |sum: &str| std::fs::write(&feed, serde_json::json!({"version": "9.9.9", "notes": "- faster", "zip": format!("file://{}", zip.display()), "sha256": sum}).to_string()).unwrap();
        write_feed(&sum);
        unsafe { std::env::set_var("TERN_UPDATE_FEED", format!("file://{}", feed.display())); }
        let l = check().unwrap().expect("9.9.9 is newer");
        assert_eq!(l.notes, "- faster");
        let got = download(&l).unwrap();
        assert!(got.ends_with("9.9.9/Tern.app") && got.join("Contents/MacOS/Tern").exists());
        // a damaged download is refused
        write_feed("0000"); let l = check().unwrap().unwrap();
        assert!(download(&l).unwrap_err().contains("damaged"));
        // an interrupted download continues where it stopped: a partial file is completed, not started again
        let d = dir().join("9.9.9"); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let bytes = std::fs::read(&zip).unwrap();
        std::fs::write(d.join("Tern.zip.part"), &bytes[..bytes.len() / 2]).unwrap();
        write_feed(&sum); let l = check().unwrap().unwrap();
        assert!(download(&l).is_ok(), "the half download was completed and checked");
        let p = PROGRESS.lock().unwrap().unwrap(); assert_eq!((p.got, p.total), (bytes.len() as u64, Some(bytes.len() as u64)));
        // the same version is "up to date"
        std::fs::write(&feed, serde_json::json!({"version": current(), "zip": "x", "sha256": "x"}).to_string()).unwrap();
        assert_eq!(check().unwrap(), None);
        unsafe { std::env::remove_var("TERN_UPDATE_FEED"); }
        let _ = std::fs::remove_dir_all(dir().join("9.9.9")); let _ = std::fs::remove_dir_all(&tmp);
    }
}
