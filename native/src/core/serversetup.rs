//! Setting up a Tern Server from Tern (0.6.7): install it over SSH, and copy your Claude Code setup to it.
//!
//! Install over SSH works as VS Code's Remote-SSH does: the user's own `ssh` (their keys, agent and ~/.ssh/config).
//! With keys it runs on its own (BatchMode); a server that asks for a password gets it from the dialog through
//! SSH_ASKPASS (OpenSSH's own way for a program to answer ssh's prompt, as VS Code does), used once and never kept.
//!
//! The Claude setup copied is what makes Claude Code yours (settings, CLAUDE.md, agents, skills, commands, output
//! styles), never a login: nothing already on the server is overwritten (settings get only the keys they lack).

/// The home folder whose ~/.claude is read or written (tests: their own, never this Mac's).
#[cfg(test)] pub static TEST_HOME: std::sync::Mutex<Option<std::path::PathBuf>> = std::sync::Mutex::new(None);
pub fn home() -> Option<std::path::PathBuf> {
    #[cfg(test)] { return TEST_HOME.lock().unwrap().clone() }
    #[allow(unreachable_code)]
    std::env::var_os("HOME").map(std::path::PathBuf::from)
}
/// The ssh program (tests: a stand-in).
#[cfg(test)] pub static TEST_SSH: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);
fn ssh_bin() -> String {
    #[cfg(test)] { if let Some(b) = TEST_SSH.lock().unwrap().clone() { return b } }
    "ssh".into()
}
/// The installer, as the release publishes it.
pub const INSTALL_URL: &str = "https://github.com/soroushrah/Tern/releases/latest/download/install-server.sh";
/// The command run on the server (TERN_DL: tests and mirrors point it elsewhere).
pub fn install_command() -> String {
    match std::env::var("TERN_DL") { Ok(dl) => format!("curl -fsSL {dl}/install-server.sh | TERN_DL={dl} sh"), Err(_) => format!("curl -fsSL {INSTALL_URL} | sh") }
}
/// A target as the user types it: `user@host`, `host`, an alias of ~/.ssh/config, with `-p port` or `:port` too.
pub fn ssh_args(target: &str) -> Result<Vec<String>, String> {
    let t = target.trim();
    if t.is_empty() || t.starts_with('-') || t.chars().any(|c| c.is_whitespace() && c != ' ') { return Err("Type the server as user@host (or a name from your ~/.ssh/config)".into()) }
    let mut parts = t.split_whitespace();
    let mut host = parts.next().unwrap_or("").to_string();
    let mut args: Vec<String> = vec![];
    match (parts.next(), parts.next()) {
        (Some("-p"), Some(p)) if p.parse::<u16>().is_ok() => args.extend(["-p".into(), p.into()]),
        (None, None) => if let Some((h, p)) = host.rsplit_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()) { args.extend(["-p".into(), p.into()]); host = h.to_string(); },
        _ => return Err("Type the server as user@host, user@host:port, or user@host -p port".into()),
    }
    if host.starts_with('-') || host.contains(['\'', '"', '`', '$', ';', '|', '&']) { return Err("That is not a server name".into()) }
    args.push(host);
    Ok(args)
}
/// The host name `ssh` really goes to (an alias resolved by ~/.ssh/config), for the address Tern connects to.
pub fn ssh_hostname(target: &str) -> Option<String> {
    let mut a = ssh_args(target).ok()?;
    a.insert(0, "-G".into());
    let o = std::process::Command::new("ssh").args(&a).stdin(std::process::Stdio::null()).output().ok()?;
    String::from_utf8_lossy(&o.stdout).lines().find_map(|l| l.strip_prefix("hostname ").map(|h| h.trim().to_string())).filter(|h| !h.is_empty())
}
/// The pairing string in a line of the installer's output.
pub fn pairing_in(line: &str) -> Option<String> {
    let i = line.find("tern-pair:")?;
    Some(line[i..].split_whitespace().next()?.trim().to_string())
}
/// Install (or update) Tern Server over SSH with the user's keys, each line of output to `on_line`; the pairing string.
/// Err("password") when the server wants a password and none was given (or it was wrong).
pub fn ssh_install(target: &str, password: Option<&str>, on_line: impl Fn(String)) -> Result<String, String> {
    let mut args = vec!["-o".to_string(), "ConnectTimeout=15".into(), "-o".into(), "StrictHostKeyChecking=accept-new".into()];
    let mut cmd = std::process::Command::new(ssh_bin());
    // the password through ssh's own askpass: a script that reads it from its environment, deleted when ssh is done
    let mut askpass: Option<std::path::PathBuf> = None;
    match password.filter(|p| !p.is_empty()) {
        Some(pw) => {
            let dir = std::env::temp_dir().join(format!("tern-askpass-{}-{}", std::process::id(), crate::core::store::uid()));
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)); }
            let f = dir.join("askpass");
            std::fs::write(&f, "#!/bin/sh\nprintf '%s\\n' \"$TERN_SSH_PW\"\n").map_err(|e| e.to_string())?;
            #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o700)); }
            cmd.env("SSH_ASKPASS", &f).env("SSH_ASKPASS_REQUIRE", "force").env("DISPLAY", ":0").env("TERN_SSH_PW", pw);
            args.extend(["-o".into(), "NumberOfPasswordPrompts=1".into()]);
            askpass = Some(dir);
        }
        None => args.extend(["-o".into(), "BatchMode=yes".into()]),
    }
    args.extend(ssh_args(target)?);
    args.push(install_command());
    cmd.args(&args);
    let r = run_install(cmd, on_line);
    if let Some(d) = &askpass { let _ = std::fs::remove_dir_all(d); }
    let (pairing, err, code) = r.map_err(|e| format!("Could not run ssh: {e}"))?;
    if let Some(p) = pairing { return Ok(p) }
    if err.contains("Permission denied") || err.contains("password") { return Err("password".into()) }
    if err.contains("Host key verification failed") { return Err("The server's host key changed since you last connected (ssh refuses it). Check it, then remove the old one with: ssh-keygen -R <host>".into()) }
    let msg = err.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("").trim().to_string();
    Err(if msg.is_empty() { format!("The install did not finish (ssh exit {code})") } else { msg })
}
/// Run an install command (ssh, gh codespace ssh): each line of its output to `on_line` (not the QR code), and the
/// pairing string it printed, what it said on stderr, its exit code.
pub fn run_install(mut cmd: std::process::Command, on_line: impl Fn(String)) -> Result<(Option<String>, String, i32), String> {
    use std::io::BufRead;
    let mut child = cmd.stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let err = child.stderr.take().map(|e| std::thread::spawn(move || { let mut s = String::new(); for l in std::io::BufReader::new(e).lines().map_while(Result::ok) { s.push_str(&l); s.push('\n'); } s }));
    let mut pairing = None;
    for l in std::io::BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        if let Some(p) = pairing_in(&l) { pairing = Some(p); }
        if !l.contains('█') && !l.contains('▀') && !l.contains('▄') && !l.trim().is_empty() { on_line(l); }
    }
    let code = child.wait().map(|s| s.code().unwrap_or(-1)).unwrap_or(-1);
    Ok((pairing, err.and_then(|t| t.join().ok()).unwrap_or_default(), code))
}

// ---------------------------------------------------------------- your Claude setup
/// What of ~/.claude is copied (relative paths): settings and instructions, and the folders of your own agents,
/// skills, commands and output styles. Never a login, a history, a project's transcripts or caches.
const FILES: &[&str] = &["settings.json", "CLAUDE.md"];
const DIRS: &[&str] = &["agents", "skills", "commands", "output-styles"];
const MAX_FILE: u64 = 1 << 20;
const MAX_ALL: u64 = 16 << 20;
/// Your Claude setup on this Mac: (path under ~/.claude, its text).
pub fn setup_files(home: &std::path::Path) -> Vec<(String, String)> {
    let base = home.join(".claude");
    let mut out: Vec<(String, String)> = vec![]; let mut total = 0u64;
    let mut add = |rel: String, p: &std::path::Path, out: &mut Vec<(String, String)>| {
        let Ok(m) = std::fs::symlink_metadata(p) else { return };
        if !m.is_file() || m.len() > MAX_FILE || total + m.len() > MAX_ALL { return }
        if let Ok(t) = std::fs::read_to_string(p) { total += m.len(); out.push((rel, t)); }
    };
    for f in FILES { add(f.to_string(), &base.join(f), &mut out); }
    for d in DIRS {
        let root = base.join(d);
        let mut stack = vec![root.clone()];
        while let Some(dir) = stack.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let p = e.path(); let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') { continue }
                let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
                if m.is_dir() { if stack.len() < 200 { stack.push(p); } continue }
                if let Ok(rel) = p.strip_prefix(&base) { add(rel.to_string_lossy().to_string(), &p, &mut out); }
            }
        }
    }
    out
}
fn merge(dst: &mut serde_json::Value, add: &serde_json::Value) {
    if let (Some(d), Some(a)) = (dst.as_object_mut(), add.as_object()) {
        for (k, v) in a { match d.get_mut(k) { Some(x) if x.is_object() && v.is_object() => merge(x, v), _ => { d.insert(k.clone(), v.clone()); } } }
    }
}
/// Settings for the server: the keys it lacks (its own stay as they are).
pub fn settings_to_add(mine: &serde_json::Value, theirs: &serde_json::Value) -> serde_json::Value {
    let mut out = serde_json::Map::new();
    if let (Some(m), Some(t)) = (mine.as_object(), theirs.as_object()) {
        for (k, v) in m {
            match t.get(k) {
                None => { out.insert(k.clone(), v.clone()); }
                Some(tv) if tv.is_object() && v.is_object() => { let sub = settings_to_add(v, tv); if sub.as_object().is_some_and(|o| !o.is_empty()) { out.insert(k.clone(), sub); } }
                _ => {}
            }
        }
    } else if theirs.is_null() { return mine.clone() }
    serde_json::Value::Object(out)
}

/// Whether a path from a device may be written under ~/.claude here: one of the setup files, or inside one of its folders.
fn allowed(rel: &str) -> bool {
    let p = std::path::Path::new(rel);
    if rel.is_empty() || p.is_absolute() || p.components().any(|c| !matches!(c, std::path::Component::Normal(_))) { return false }
    FILES.contains(&rel) || DIRS.iter().any(|d| rel.starts_with(&format!("{d}/")))
}
/// Put a device's Claude setup into ~/.claude here: files it lacks are added, its own are kept; settings get only the
/// keys they lack. (added, kept)
pub fn apply_setup(home: &std::path::Path, files: &[(String, String)]) -> Result<(Vec<String>, Vec<String>), String> {
    let base = home.join(".claude");
    let (mut added, mut kept) = (vec![], vec![]);
    let mut total = 0usize;
    for (rel, text) in files {
        if !allowed(rel) { return Err(format!("{rel} is not part of a Claude setup")) }
        total += text.len(); if text.len() as u64 > MAX_FILE || total as u64 > MAX_ALL { return Err("The setup is too large".into()) }
        let dst = base.join(rel);
        if let Some(d) = dst.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
        // a link placed there is never followed
        if std::fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_symlink()) { kept.push(rel.clone()); continue }
        if rel == "settings.json" {
            let mine: serde_json::Value = serde_json::from_str(text).map_err(|_| "Your settings.json is not valid JSON".to_string())?;
            let theirs: Option<serde_json::Value> = std::fs::read_to_string(&dst).ok().and_then(|t| serde_json::from_str(&t).ok());
            let had = dst.exists();
            if had && theirs.is_none() { kept.push(rel.clone()); continue } // not JSON there: left alone
            let mut out = theirs.clone().unwrap_or(serde_json::json!({}));
            let add = settings_to_add(&mine, theirs.as_ref().unwrap_or(&serde_json::Value::Null));
            if add.as_object().is_some_and(|o| o.is_empty()) { kept.push(rel.clone()); continue }
            merge(&mut out, &add);
            std::fs::write(&dst, serde_json::to_string_pretty(&out).unwrap_or_default()).map_err(|e| e.to_string())?;
            added.push(rel.clone()); continue
        }
        if dst.exists() { kept.push(rel.clone()); continue }
        std::fs::write(&dst, text).map_err(|e| e.to_string())?;
        added.push(rel.clone());
    }
    Ok((added, kept))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_target_is_read_as_ssh_reads_it() {
        assert_eq!(ssh_args("dev@box.example.com").unwrap(), vec!["dev@box.example.com"]);
        assert_eq!(ssh_args("dev@box:2222").unwrap(), vec!["-p", "2222", "dev@box"]);
        assert_eq!(ssh_args("dev@box -p 2222").unwrap(), vec!["-p", "2222", "dev@box"]);
        assert_eq!(ssh_args("myalias").unwrap(), vec!["myalias"]);
        for bad in ["", "-oProxyCommand=x", "a;rm", "a $(x)", "a b c d"] { assert!(ssh_args(bad).is_err(), "{bad}"); }
        assert_eq!(pairing_in("  tern-pair:abc:CODE-1:1.2.3.4:47490  ").as_deref(), Some("tern-pair:abc:CODE-1:1.2.3.4:47490"));
    }
    #[test]
    fn install_over_ssh_with_keys_or_a_password_ends_with_the_pairing_string() {
        let d = std::env::temp_dir().join(format!("tern-ssh-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let ssh = d.join("ssh");
        // a server that takes only the password "hunter22" (asked through SSH_ASKPASS, as OpenSSH does)
        std::fs::write(&ssh, "#!/bin/sh\n[ -n \"$SSH_ASKPASS\" ] || { echo 'dev@box: Permission denied (publickey,password).' >&2; exit 255; }\npw=$(\"$SSH_ASKPASS\" 'password:')\n[ \"$pw\" = hunter22 ] || { echo 'Permission denied, please try again.' >&2; exit 255; }\necho 'Installing Tern Server 0.6.7…'\necho '█▀▀▀▀▀█'\necho 'Pairing string:  tern-pair:abcd:CODE-12:10.0.0.5:47490'\n").unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_SSH.lock().unwrap() = Some(ssh.to_string_lossy().to_string());
        let lines = std::sync::Mutex::new(vec![]);
        assert_eq!(ssh_install("dev@box", None, |l| lines.lock().unwrap().push(l)), Err("password".into()), "no key: asks for the password");
        assert_eq!(ssh_install("dev@box", Some("wrong"), |_| {}), Err("password".into()));
        let got = ssh_install("dev@box", Some("hunter22"), |l| lines.lock().unwrap().push(l));
        *TEST_SSH.lock().unwrap() = None;
        assert_eq!(got.as_deref(), Ok("tern-pair:abcd:CODE-12:10.0.0.5:47490"));
        let l = lines.lock().unwrap();
        assert!(l.iter().any(|x| x.contains("Installing")) && !l.iter().any(|x| x.contains('█')), "progress without the QR code: {l:?}");
        // the askpass script is gone (the password is never left on disk)
        assert!(!std::fs::read_dir(std::env::temp_dir()).unwrap().flatten().any(|e| e.file_name().to_string_lossy().starts_with(&format!("tern-askpass-{}-", std::process::id()))));
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn the_setup_never_carries_a_login_and_never_overwrites() {
        let h = std::env::temp_dir().join(format!("tern-setup-{}", std::process::id())); let c = h.join(".claude");
        std::fs::create_dir_all(c.join("agents")).unwrap(); std::fs::create_dir_all(c.join("projects/x")).unwrap(); std::fs::create_dir_all(c.join("skills/s1")).unwrap();
        for (p, t) in [("settings.json", "{\"model\":\"opus\"}"), (".credentials.json", "SECRET"), ("agents/rev.md", "a"), ("skills/s1/SKILL.md", "s"), ("projects/x/t.jsonl", "chat"), ("history.jsonl", "h")] { std::fs::write(c.join(p), t).unwrap(); }
        let got: Vec<String> = setup_files(&h).into_iter().map(|x| x.0).collect();
        let _ = std::fs::remove_dir_all(&h);
        assert!(got.contains(&"settings.json".to_string()) && got.contains(&"agents/rev.md".to_string()) && got.contains(&"skills/s1/SKILL.md".to_string()), "{got:?}");
        assert!(!got.iter().any(|g| g.contains("credentials") || g.starts_with("projects") || g.contains("history")), "{got:?}");
        let add = settings_to_add(&serde_json::json!({"model": "opus", "permissions": {"allow": ["x"], "deny": ["y"]}, "env": {"A": "1"}}), &serde_json::json!({"model": "sonnet", "permissions": {"allow": ["z"]}}));
        assert_eq!(add, serde_json::json!({"permissions": {"deny": ["y"]}, "env": {"A": "1"}}), "only what the server lacks");
        // put on the server: theirs kept, the rest added, nothing outside ~/.claude's setup
        let srv = std::env::temp_dir().join(format!("tern-setup-srv-{}", std::process::id())); std::fs::create_dir_all(srv.join(".claude/agents")).unwrap();
        std::fs::write(srv.join(".claude/settings.json"), "{\"model\":\"sonnet\"}").unwrap(); std::fs::write(srv.join(".claude/agents/rev.md"), "theirs").unwrap();
        let files = vec![("settings.json".to_string(), "{\"model\":\"opus\",\"env\":{\"A\":\"1\"}}".to_string()), ("agents/rev.md".into(), "mine".into()), ("skills/s1/SKILL.md".into(), "s".into())];
        let (added, kept) = apply_setup(&srv, &files).unwrap();
        assert_eq!((added.len(), kept), (2, vec!["agents/rev.md".to_string()]));
        assert_eq!(std::fs::read_to_string(srv.join(".claude/agents/rev.md")).unwrap(), "theirs");
        let st: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(srv.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(st, serde_json::json!({"model": "sonnet", "env": {"A": "1"}}));
        for bad in ["../x", "/etc/passwd", ".credentials.json", "projects/x.jsonl", "agents/../../x"] { assert!(apply_setup(&srv, &[(bad.into(), "x".into())]).is_err(), "{bad}"); }
        let _ = std::fs::remove_dir_all(&srv);
    }
}
