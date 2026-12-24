//! Tern Server's service (start with the machine) and its updates.
//! - Linux with systemd: a user service (~/.config/systemd/user/tern-server.service) with lingering on, so it runs
//!   with nobody logged in; it restarts by itself (an update is a restart).
//! - macOS: a LaunchAgent (~/Library/LaunchAgents/dev.tern.server.plist) running Tern.app --server run.
//! - Linux without systemd (containers, some VMs): started in the background now, and at boot by cron when cron is
//!   there.
//! Updates (Linux): latest.json of the newest release names each Linux build with its SHA-256; the file is
//! downloaded, checked, put in place of this program, and the server restarts.
use std::path::PathBuf;
use std::process::{Command, Stdio};

const UNIT: &str = "tern-server";
const LABEL: &str = "dev.tern.server";

fn home() -> String { std::env::var("HOME").unwrap_or_else(|_| "/".into()) }
/// This program's path (after an update replaced its file, Linux names the running one "… (deleted)": the new file is
/// at the same path without that).
fn exe() -> Result<PathBuf, String> { let p = std::env::current_exe().map_err(|e| e.to_string())?; Ok(PathBuf::from(p.to_string_lossy().trim_end_matches(" (deleted)").to_string())) }
fn ok(cmd: &str, args: &[&str]) -> bool { Command::new(cmd).args(args).stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()) }
fn out(cmd: &str, args: &[&str]) -> String { Command::new(cmd).args(args).output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default() }
fn user() -> String { std::env::var("USER").ok().filter(|u| !u.is_empty()).unwrap_or_else(|| out("id", &["-un"])) }
/// The login shell's PATH (a service has a bare one: Claude Code, node, docker must be found as in a terminal).
fn login_path() -> String {
    // after a marker: a profile that prints a greeting does not end up in it
    let raw = out(&crate::core::fsx::login_shell(), &["-lc", "printf '\n__TERN_PATH__%s\n' \"$PATH\""]);
    let p = raw.lines().find_map(|l| l.strip_prefix("__TERN_PATH__")).unwrap_or("").to_string();
    let base = if p.is_empty() { std::env::var("PATH").unwrap_or_default() } else { p };
    format!("{}/.local/bin:{base}", home())
}
/// systemd runs this machine (systemd's own test, sd_booted: /run/systemd/system exists) and has a user manager.
/// A container (a codespace) may have systemctl and answer it while systemd itself is not running.
fn systemd_user() -> bool { !cfg!(target_os = "macos") && std::path::Path::new("/run/systemd/system").is_dir() && ok("systemctl", &["--user", "show-environment"]) }
fn unit_path() -> PathBuf { PathBuf::from(home()).join(".config/systemd/user").join(format!("{UNIT}.service")) }
fn plist_path() -> PathBuf { PathBuf::from(home()).join("Library/LaunchAgents").join(format!("{LABEL}.plist")) }
/// How the server is started now, in words.
pub fn service_state() -> String {
    if cfg!(target_os = "macos") {
        if !plist_path().exists() { return "not installed (tern-server service install)".into() }
        return if ok("launchctl", &["print", &format!("gui/{}/{LABEL}", out("id", &["-u"]))]) { "installed (launchd), loaded".into() } else { "installed (launchd), not loaded".into() }
    }
    // (a unit file left by an install where systemd only seemed to run, as in a codespace: not what starts it)
    if unit_path().exists() && systemd_user() {
        let active = out("systemctl", &["--user", "is-active", UNIT]);
        let linger = out("loginctl", &["show-user", &user(), "-p", "Linger", "--value"]);
        return format!("systemd user service: {active}{}", if linger == "yes" { ", runs with nobody logged in" } else { " — stops when you log out: sudo loginctl enable-linger $USER" });
    }
    if std::env::var("CODESPACES").is_ok_and(|c| c == "true") { return if crate::core::server::running_pid().is_some() { "running; the codespace starts it each time it starts (Tern's dev container setup)".into() } else { "not running: it starts when the codespace starts (Tern's setup), or now with  tern-server service install".into() } }
    if crate::core::server::running_pid().is_some() { "running in the background (no service: it does not start again after a reboot unless cron starts it)".into() } else { "not installed (tern-server service install)".into() }
}

/// `tern-server service install | uninstall | status | restart`
pub fn service(what: &str) -> Result<(), String> {
    match what {
        "install" => install(),
        "uninstall" => uninstall(),
        "restart" => restart(),
        _ => { println!("{}", service_state()); Ok(()) }
    }
}

fn install() -> Result<(), String> {
    let exe = exe()?; let exe_s = exe.to_string_lossy().to_string();
    std::fs::create_dir_all(crate::core::server::dir()).map_err(|e| e.to_string())?;
    let log = crate::core::server::dir().join("service.out").to_string_lossy().to_string();
    if cfg!(target_os = "macos") {
        let plist = format!(r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Label</key><string>{LABEL}</string>
<key>ProgramArguments</key><array><string>{exe_s}</string><string>--server</string><string>run</string></array>
<key>RunAtLoad</key><true/>
<key>KeepAlive</key><true/>
<key>ProcessType</key><string>Interactive</string>
<key>EnvironmentVariables</key><dict><key>PATH</key><string>{}</string></dict>
<key>StandardOutPath</key><string>{log}</string>
<key>StandardErrorPath</key><string>{log}</string>
</dict></plist>
"#, xml(&login_path()));
        let p = plist_path();
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, plist).map_err(|e| e.to_string())?;
        let dom = format!("gui/{}", out("id", &["-u"]));
        let _ = ok("launchctl", &["bootout", &format!("{dom}/{LABEL}")]);
        if !ok("launchctl", &["bootstrap", &dom, &p.to_string_lossy()]) { return Err("launchctl could not load the service (are you logged in to the desktop?)".into()) }
        println!("Installed: Tern Server starts when you log in, and runs without Tern's window.\nStay logged in (System Settings → Users & Groups → Automatic login).");
        return Ok(())
    }
    if systemd_user() {
        let unit = format!("[Unit]\nDescription=Tern Server\nAfter=network-online.target\n\n[Service]\nExecStart=\"{exe_s}\" run\nRestart=always\nRestartSec=3\nEnvironment=\"PATH={}\"\nEnvironment=\"SHELL={}\"\nEnvironment=\"HOME={}\"\n\n[Install]\nWantedBy=default.target\n", login_path(), crate::core::fsx::user_shell(), home());
        let p = unit_path();
        std::fs::create_dir_all(p.parent().unwrap()).map_err(|e| e.to_string())?;
        std::fs::write(&p, unit).map_err(|e| e.to_string())?;
        let started = ok("systemctl", &["--user", "daemon-reload"]) && ok("systemctl", &["--user", "enable", "--now", UNIT]);
        // it says it started, but is it running? (else: started in the background, as without systemd)
        if started && !ok("systemctl", &["--user", "is-active", "--quiet", UNIT]) { start_background(&exe_s, &log)?; println!("Started in the background (systemd did not start it)."); return Ok(()) }
        if !started { return Err("systemctl could not start the service (journalctl --user -u tern-server tells why)".into()) }
        // with nobody logged in, a user's services stop unless lingering is on
        let lingers = out("loginctl", &["show-user", &user(), "-p", "Linger", "--value"]) == "yes" || ok("loginctl", &["enable-linger", &user()]);
        println!("Installed: a systemd user service ({UNIT}); it restarts by itself.");
        if !lingers { println!("One more step, as an administrator, so it keeps running when you log out:\n  sudo loginctl enable-linger {}", user()); }
        return Ok(())
    }
    // no systemd (a container, some VMs): start it now; cron starts it at boot when there is cron
    start_background(&exe_s, &log)?;
    let cron = format!("@reboot {exe_s} run >> {log} 2>&1");
    let has_cron = ok("sh", &["-c", "command -v crontab"]);
    if has_cron {
        let now = out("sh", &["-c", "crontab -l 2>/dev/null"]);
        if !now.contains(&cron) { let all = format!("{}{cron}\n", if now.is_empty() { String::new() } else { format!("{now}\n") }); let mut c = Command::new("crontab").arg("-").stdin(Stdio::piped()).spawn().map_err(|e| e.to_string())?; { use std::io::Write; let _ = c.stdin.take().unwrap().write_all(all.as_bytes()); } let _ = c.wait(); }
    }
    println!("Started in the background (this machine has no systemd).{}", if has_cron { " cron starts it again after a reboot." } else { " It does not start again after a reboot: run  tern-server service install  then, or start it from your container's entry point." });
    Ok(())
}
fn start_background(exe: &str, log: &str) -> Result<(), String> {
    if crate::core::server::running_pid().is_some() { return Ok(()) }
    let f = std::fs::OpenOptions::new().create(true).append(true).open(log).map_err(|e| e.to_string())?;
    Command::new("setsid").args([exe, "run"]).stdin(Stdio::null()).stdout(f.try_clone().map_err(|e| e.to_string())?).stderr(f).spawn()
        .or_else(|_| Command::new(exe).arg("run").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()).map_err(|e| e.to_string())?;
    Ok(())
}
fn uninstall() -> Result<(), String> {
    if cfg!(target_os = "macos") { let _ = ok("launchctl", &["bootout", &format!("gui/{}/{LABEL}", out("id", &["-u"]))]); let _ = std::fs::remove_file(plist_path()); println!("Removed: Tern Server no longer starts by itself."); return Ok(()) }
    if unit_path().exists() { if systemd_user() { let _ = ok("systemctl", &["--user", "disable", "--now", UNIT]); } let _ = std::fs::remove_file(unit_path()); let _ = ok("systemctl", &["--user", "daemon-reload"]); }
    if let Some(pid) = crate::core::server::running_pid() { crate::core::server::stop(pid); }
    let _ = std::fs::remove_file(crate::core::server::dir().join("server.pid"));
    let now = out("sh", &["-c", "crontab -l 2>/dev/null"]);
    if now.contains("tern-server") || now.contains(" run >> ") && now.contains(".tern/server") { let keep: String = now.lines().filter(|l| !(l.starts_with("@reboot") && l.contains(".tern/server"))).map(|l| format!("{l}\n")).collect(); let mut c = Command::new("crontab").arg("-").stdin(Stdio::piped()).spawn().map_err(|e| e.to_string())?; { use std::io::Write; let _ = c.stdin.take().unwrap().write_all(keep.as_bytes()); } let _ = c.wait(); }
    println!("Removed: Tern Server is stopped and no longer starts by itself. Its folder ~/.tern/server (ID, devices) is kept.");
    Ok(())
}
/// Restart from inside the server (an update it made itself): with a service, ending is enough (systemd and launchd
/// start it again); without one it starts the new program first (the serving lock is let go as this one ends).
pub fn restart_self() -> ! {
    crate::core::server::log("restarting into the new version");
    if let Some(f) = crate::core::server::BEFORE_RESTART.lock().unwrap().as_ref() { f(); }
    let _ = std::fs::remove_file(crate::core::server::dir().join("server.pid"));
    // (a unit file where systemd does not run, as in a codespace, starts nothing: the server starts itself again)
    let managed = cfg!(target_os = "macos") || (unit_path().exists() && systemd_user());
    if !managed { if let Ok(exe) = exe() { let log = crate::core::server::dir().join("service.out"); let _ = Command::new("sh").args(["-c", &format!("sleep 1; exec setsid \"$0\" run >> \"$1\" 2>&1 < /dev/null &"), &exe.to_string_lossy(), &log.to_string_lossy()]).spawn(); } }
    std::process::exit(0)
}
fn restart() -> Result<(), String> {
    if cfg!(target_os = "macos") { return if ok("launchctl", &["kickstart", "-k", &format!("gui/{}/{LABEL}", out("id", &["-u"]))]) { Ok(()) } else { Err("Not installed as a service (tern-server service install)".into()) } }
    if unit_path().exists() && systemd_user() { return if ok("systemctl", &["--user", "restart", UNIT]) { Ok(()) } else { Err("systemctl could not restart it".into()) } }
    if let Some(pid) = crate::core::server::running_pid() { crate::core::server::stop(pid); for _ in 0..40 { if !crate::core::server::alive(pid) { break } std::thread::sleep(std::time::Duration::from_millis(150)); } }
    let _ = std::fs::remove_file(crate::core::server::dir().join("server.pid"));
    let exe = exe()?; start_background(&exe.to_string_lossy(), &crate::core::server::dir().join("service.out").to_string_lossy())
}
fn xml(s: &str) -> String { s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;") }

/// This machine's Linux build name in latest.json ("linux-x86_64", "linux-aarch64").
pub fn build_name() -> String { format!("linux-{}", std::env::consts::ARCH) }
/// The newest Tern Server: checked against its SHA-256 and put in place of this program; then restarted (the service
/// starts the new one; `interactive` says what happens). Err when there is nothing to do or it failed.
/// (0.11.0) Whether a newer Tern Server is out (read only; nothing downloaded).
pub fn update_available() -> bool {
    if cfg!(target_os = "macos") { return false }
    let url = std::env::var("TERN_UPDATE_URL").unwrap_or_else(|_| "https://github.com/tern-ide/Tern/releases/latest/download/latest.json".into());
    crate::core::http::get(&url, &[]).ok().filter(|r| (200..300).contains(&r.status)).and_then(|r| serde_json::from_slice::<serde_json::Value>(&r.body).ok())
        .and_then(|v| v["version"].as_str().map(str::to_string)).is_some_and(|v| crate::core::update::newer(&v, crate::core::update::current()))
}
pub fn update(interactive: bool) -> Result<(), String> {
    if cfg!(target_os = "macos") { return Err("On macOS, Tern Server is part of the Tern app: it updates with it (Tern → Check for Updates…).".into()) }
    let url = std::env::var("TERN_UPDATE_URL").unwrap_or_else(|_| "https://github.com/tern-ide/Tern/releases/latest/download/latest.json".into());
    // (0.9.8) Tern's own HTTPS (no curl program: a minimal server has none)
    let latest: serde_json::Value = crate::core::http::get(&url, &[]).ok().filter(|r| (200..300).contains(&r.status)).and_then(|r| serde_json::from_slice(&r.body).ok()).ok_or("Could not read the newest version from GitHub (network?)".to_string())?;
    let v = latest["version"].as_str().unwrap_or("").to_string();
    if !v.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-') || v.is_empty() { return Err("The newest version's name is not a version: not used".into()) }
    if !crate::core::update::newer(&v, crate::core::update::current()) { if interactive { println!("Up to date (Tern Server {}).", crate::core::update::current()); } return Ok(()) }
    let b = &latest["server"][build_name()];
    let (Some(file), Some(sum)) = (b["url"].as_str(), b["sha256"].as_str()) else { return Err(format!("Tern {v} has no Tern Server for {} yet", build_name())) };
    if interactive { println!("Updating to Tern Server {v}…"); }
    // a folder only this user can open, new each time (another user of the machine cannot put a program in it)
    let tmp = crate::core::server::dir().join("update");
    let _ = std::fs::remove_dir_all(&tmp);
    { use std::os::unix::fs::DirBuilderExt; std::fs::DirBuilder::new().recursive(false).mode(0o700).create(&tmp).map_err(|e| format!("Could not make {}: {e}", tmp.display()))?; }
    let tgz = tmp.join("tern-server.tar.gz");
    crate::core::http::download(&crate::core::installs::Permit::tern_itself(), file, &tgz, None).map_err(|e| format!("The download failed: {e}"))?;
    let got = { use sha2::Digest; let b = std::fs::read(&tgz).map_err(|e| e.to_string())?; sha2::Sha256::digest(&b).iter().map(|x| format!("{x:02x}")).collect::<String>() };
    if got != sum.to_lowercase() { let _ = std::fs::remove_dir_all(&tmp); return Err("The download is not the one the release names (its SHA-256 differs): not used".into()) }
    if !ok("tar", &["-xzf", &tgz.to_string_lossy(), "-C", &tmp.to_string_lossy()]) { return Err("Could not unpack the download".into()) }
    let new = tmp.join("tern-server");
    if !ok(&new.to_string_lossy(), &["version"]) { return Err("The new program does not run on this machine: not used".into()) }
    let me = exe()?;
    let next = me.with_extension("new");
    std::fs::copy(&new, &next).map_err(|e| format!("Could not write next to {}: {e}", me.display()))?;
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&next, std::fs::Permissions::from_mode(0o755)); }
    std::fs::rename(&next, &me).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&tmp);
    crate::core::server::log(&format!("updated to {v}"));
    if interactive { println!("Updated to {v}."); }
    // the running server restarts into it (the service starts it again; without one it is started anew)
    match crate::core::server::running_pid() {
        Some(pid) if pid == std::process::id() => restart_self(),
        Some(_) => { let _ = restart(); }
        None => {}
    }
    Ok(())
}
