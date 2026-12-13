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
/// Held by every test that puts a stand-in ssh in place (they run at the same time otherwise).
#[cfg(test)] pub static SSH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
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
        (None, None) => {
            let (user, h) = match host.rsplit_once('@') { Some((u, h)) => (format!("{u}@"), h.to_string()), None => (String::new(), host.clone()) };
            // [IPv6]:port or [IPv6] (ssh itself does not read brackets); a bare IPv6 address is the host, whole;
            // host:port only with one colon
            if let Some(rest) = h.strip_prefix('[') {
                let (addr, after) = rest.split_once(']').ok_or("A [ without its ] in the address")?;
                if let Some(p) = after.strip_prefix(':') { if p.parse::<u16>().is_err() { return Err("The port after ]: is a number".into()) } args.extend(["-p".into(), p.into()]); } else if !after.is_empty() { return Err("Type [address]:port".into()) }
                host = format!("{user}{addr}");
            } else if h.matches(':').count() == 1 {
                if let Some((hh, p)) = h.split_once(':').filter(|(_, p)| p.parse::<u16>().is_ok()) { args.extend(["-p".into(), p.into()]); host = format!("{user}{hh}"); }
            }
        }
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
    let signed_in = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let si = signed_in.clone();
    let r = run_install(cmd, move |l| { si.store(true, std::sync::atomic::Ordering::SeqCst); on_line(l) });
    if let Some(d) = &askpass { let _ = std::fs::remove_dir_all(d); }
    let (pairing, err, code) = r.map_err(|e| format!("Could not run ssh: {e}"))?;
    let pairing = pairing.map(|p| fix_pairing(&p, target));
    if let Some(p) = pairing { return Ok(p) }
    // a password is asked for only when ssh says the server takes one and it did not sign in (the install printed
    // nothing); "Permission denied" from the install itself is that error, said as it is
    if !signed_in.load(std::sync::atomic::Ordering::SeqCst) && password_methods(&err) { return Err("password".into()) }
    if !signed_in.load(std::sync::atomic::Ordering::SeqCst) && err.contains("Permission denied (") { return Err("This server does not let you in with your SSH keys and takes no password: add your public key to its ~/.ssh/authorized_keys (ssh-copy-id), then try again".into()) }
    if err.contains("Host key verification failed") { return Err("The server's host key changed since you last connected (ssh refuses it). Check it, then remove the old one with: ssh-keygen -R <host>".into()) }
    let msg = err.lines().filter(|l| !l.trim().is_empty()).last().unwrap_or("").trim().to_string();
    Err(if msg.is_empty() { format!("The install did not finish (ssh exit {code})") } else { msg })
}
/// Whether ssh's refusal says the server takes a password: "Permission denied (publickey,password)".
fn password_methods(err: &str) -> bool {
    err.lines().filter_map(|l| l.split_once("Permission denied (").map(|x| x.1)).any(|m| m.split([',', ')']).any(|x| x.trim() == "password" || x.trim() == "keyboard-interactive"))
}
/// A pairing string as Tern should use it: a private or loopback address in it (the server's own view) is replaced
/// by the host ssh reached; IPv6 in brackets.
pub fn fix_pairing(pairing: &str, target: &str) -> String {
    let Some((id, code, addr)) = crate::core::server::parse_pairing(pairing) else { return pairing.to_string() };
    let port = addr.as_deref().and_then(|a| a.rsplit_once(':')).map(|(_, p)| p.to_string()).filter(|p| p.parse::<u16>().is_ok()).unwrap_or("47490".into());
    let inner_ip = addr.as_deref().and_then(|a| a.rsplit_once(':').map(|x| x.0.trim_matches(['[', ']']).to_string())).and_then(|h| h.parse::<std::net::IpAddr>().ok());
    let private = |ip: &std::net::IpAddr| match ip { std::net::IpAddr::V4(v) => v.is_private() || v.is_loopback() || v.is_link_local() || (v.octets()[0] == 100 && (64..128).contains(&v.octets()[1])), std::net::IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00 || (v.segments()[0] & 0xffc0) == 0xfe80 };
    if addr.is_some() && !inner_ip.as_ref().is_some_and(private) { return pairing.to_string() }
    let Some(h) = ssh_hostname(target) else { return pairing.to_string() };
    if h == "localhost" || h.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback()) { return pairing.to_string() }
    let h = if h.contains(':') && !h.starts_with('[') { format!("[{h}]") } else { h };
    crate::core::server::pairing_string(&id, &code, Some(&format!("{h}:{port}")))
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
/// One file of the setup: path under ~/.claude, its content (text, or base64 when `b64`), its permission bits.
pub type SetupFile = (String, String, u32, bool);
/// Settings that are a login or point at this Mac, never copied: keys and tokens (`env`), helpers that print a key,
/// hooks and a status line (commands with this Mac's paths, run for everyone there), and what lets Claude do more
/// without asking (`permissions.allow`, `defaultMode`, `additionalDirectories`).
const LEFT_OUT: &[&str] = &["env", "apiKeyHelper", "awsAuthRefresh", "awsCredentialExport", "gcpAuthRefresh", "otelHeadersHelper", "hooks", "statusLine", "forceLoginMethod", "forceLoginOrgUUID", "enableAllProjectMcpServers", "skipDangerousModePermissionPrompt", "fileSuggestion"];
/// Settings as they may go to a server, and the names left out.
pub fn safe_settings(v: &serde_json::Value) -> (serde_json::Value, Vec<String>) {
    let mut v = v.clone(); let mut out = vec![];
    if let Some(o) = v.as_object_mut() {
        for k in LEFT_OUT { if o.remove(*k).is_some() { out.push(k.to_string()); } }
        if let Some(p) = o.get_mut("permissions").and_then(|p| p.as_object_mut()) { for k in ["allow", "defaultMode", "additionalDirectories"] { if p.remove(k).is_some() { out.push(format!("permissions.{k}")); } } }
    }
    (v, out)
}
/// Your Claude setup on this Mac, and what was left out (and why).
pub fn setup_files_ex(home: &std::path::Path) -> (Vec<SetupFile>, Vec<String>) {
    use std::os::unix::fs::PermissionsExt;
    let base = home.join(".claude");
    let mut out: Vec<SetupFile> = vec![]; let mut skipped: Vec<String> = vec![]; let mut total = 0u64;
    let mut add = |rel: String, p: &std::path::Path, out: &mut Vec<SetupFile>, skipped: &mut Vec<String>| {
        let Ok(m) = std::fs::metadata(p) else { return };
        if !m.is_file() { return }
        if m.len() > MAX_FILE || total + m.len() > MAX_ALL { skipped.push(format!("{rel} (too large)")); return }
        let Ok(b) = std::fs::read(p) else { skipped.push(format!("{rel} (not readable)")); return };
        total += m.len();
        let mode = m.permissions().mode() & 0o777;
        match String::from_utf8(b) {
            Ok(t) if rel == "settings.json" => {
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { skipped.push("settings.json (not valid JSON)".into()); return };
                let (v, left) = safe_settings(&v);
                if !left.is_empty() { skipped.push(format!("from settings.json: {} (keys, logins and this Mac's commands stay here)", left.join(", "))); }
                out.push((rel, serde_json::to_string_pretty(&v).unwrap_or_default(), mode, false));
            }
            Ok(t) => out.push((rel, t, mode, false)),
            Err(_) if rel == "settings.json" => skipped.push("settings.json (not plain text)".into()),
            Err(e) => { use base64::Engine; out.push((rel, base64::engine::general_purpose::STANDARD.encode(e.into_bytes()), mode, true)); }
        }
    };
    for f in FILES { add(f.to_string(), &base.join(f), &mut out, &mut skipped); }
    for d in DIRS {
        // a folder that is a link (skills kept in a repository) is followed, a few levels deep
        let mut stack = vec![(base.join(d), std::path::PathBuf::from(d), 0u32)];
        while let Some((dir, rel_dir, depth)) = stack.pop() {
            for e in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let name = e.file_name().to_string_lossy().to_string();
                if name.starts_with('.') { continue }
                let (p, rel) = (e.path(), rel_dir.join(&name));
                let Ok(m) = std::fs::metadata(&p) else { continue };
                if m.is_dir() { if depth < 12 && stack.len() < 500 { stack.push((p, rel, depth + 1)); } continue }
                add(rel.to_string_lossy().to_string(), &p, &mut out, &mut skipped);
            }
        }
    }
    // what did not fit, said in a few words (a folder of thousands of files is one line, not thousands)
    let (big, mut rest): (Vec<String>, Vec<String>) = skipped.into_iter().partition(|x| x.ends_with(" (too large)"));
    if !big.is_empty() { rest.push(format!("{} file{} over the size limit ({} MB in all, {} MB a file), e.g. {}", big.len(), if big.len() == 1 { "" } else { "s" }, MAX_ALL >> 20, MAX_FILE >> 20, big.iter().take(3).map(|b| b.trim_end_matches(" (too large)")).collect::<Vec<_>>().join(", "))); }
    let more = rest.len().saturating_sub(10);
    rest.truncate(10); if more > 0 { rest.push(format!("and {more} more")); }
    (out, rest)
}
pub fn setup_files(home: &std::path::Path) -> Vec<SetupFile> { setup_files_ex(home).0 }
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
pub fn apply_setup(home: &std::path::Path, files: &[SetupFile]) -> Result<(Vec<String>, Vec<String>), String> {
    let base = home.join(".claude");
    let (mut added, mut kept) = (vec![], vec![]);
    let mut total = 0usize;
    for (rel, data, mode, b64) in files {
        if !allowed(rel) { return Err(format!("{rel} is not part of a Claude setup")) }
        let bytes: Vec<u8> = if *b64 { use base64::Engine; base64::engine::general_purpose::STANDARD.decode(data).map_err(|_| format!("{rel} did not arrive whole"))? } else { data.clone().into_bytes() };
        let text = data;
        total += bytes.len(); if bytes.len() as u64 > MAX_FILE || total as u64 > MAX_ALL { return Err("The setup is too large".into()) }
        let dst = base.join(rel);
        if let Some(d) = dst.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
        // a link placed there is never followed
        if std::fs::symlink_metadata(&dst).is_ok_and(|m| m.file_type().is_symlink()) { kept.push(rel.clone()); continue }
        if rel == "settings.json" {
            let mine: serde_json::Value = serde_json::from_str(text).map_err(|_| "Your settings.json is not valid JSON".to_string())?;
            // (again here: a device of an older or other build never puts a key into this machine's settings)
            let mine = safe_settings(&mine).0;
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
        std::fs::write(&dst, &bytes).map_err(|e| e.to_string())?;
        // runnable stays runnable (a skill's scripts); never more than the owner's own bits plus read for others
        { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&dst, std::fs::Permissions::from_mode((mode & 0o755) | 0o600)); }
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
        std::fs::write(&ssh, "#!/bin/sh\n[ -n \"$SSH_ASKPASS\" ] || { echo 'dev@box: Permission denied (publickey,password).' >&2; exit 255; }\npw=$(\"$SSH_ASKPASS\" 'password:')\n[ \"$pw\" = hunter22 ] || { echo 'Permission denied, please try again.' >&2; echo 'dev@box: Permission denied (publickey,password).' >&2; exit 255; }\necho 'Installing Tern Server 0.6.7…'\necho '█▀▀▀▀▀█'\necho 'Pairing string:  tern-pair:abcd:CODE-12:10.0.0.5:47490'\n").unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&ssh, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let _g = SSH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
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
        let files: Vec<SetupFile> = vec![("settings.json".to_string(), "{\"model\":\"opus\",\"effortLevel\":\"high\"}".to_string(), 0o644, false), ("agents/rev.md".into(), "mine".into(), 0o644, false), ("skills/s1/SKILL.md".into(), "s".into(), 0o644, false)];
        let (added, kept) = apply_setup(&srv, &files).unwrap();
        assert_eq!((added.len(), kept), (2, vec!["agents/rev.md".to_string()]));
        assert_eq!(std::fs::read_to_string(srv.join(".claude/agents/rev.md")).unwrap(), "theirs");
        let st: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(srv.join(".claude/settings.json")).unwrap()).unwrap();
        assert_eq!(st, serde_json::json!({"model": "sonnet", "effortLevel": "high"}));
        for bad in ["../x", "/etc/passwd", ".credentials.json", "projects/x.jsonl", "agents/../../x"] { assert!(apply_setup(&srv, &[(bad.into(), "x".into(), 0o644, false)]).is_err(), "{bad}"); }
        let _ = std::fs::remove_dir_all(&srv);
    }
}

/// Review of 0.6.7 (plans/review-0.6.7.md): each test fails today for the reason in its name.
/// Run one at a time: `cargo test review_067_<name> -- --ignored --nocapture`.
#[cfg(test)]
mod review_067 {
    use super::*;
    use super::SSH_LOCK as LOCK;
    fn stand_in(name: &str, script: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("tern-rv067-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("ssh"); std::fs::write(&f, format!("#!/bin/sh\n{script}\n")).unwrap();
        { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        *TEST_SSH.lock().unwrap() = Some(f.to_string_lossy().to_string());
        d
    }

    /// B4. `dev@2001:db8::1` is a server as ssh reads it (checked with OpenSSH 10.2: `ssh -G dev@2001:db8::1` gives
    /// hostname 2001:db8::1, port 22). Tern takes the last group for a port; and ssh itself does not read `[::1]`
    /// ("Could not resolve hostname [::1]"), so the bracket form has to be taken apart here.
    #[test]
    fn review_067_an_ipv6_server_is_reached_at_its_own_address() {
        assert_eq!(ssh_args("dev@2001:db8::1").unwrap(), vec!["dev@2001:db8::1"], "a bare IPv6 address is the host, whole");
        assert_eq!(ssh_args("dev@fe80::22").unwrap(), vec!["dev@fe80::22"]);
        assert_eq!(ssh_args("dev@[2001:db8::1]:2222").unwrap(), vec!["-p", "2222", "dev@2001:db8::1"], "brackets with a port, as people write it");
        assert_eq!(ssh_args("[::1]").unwrap(), vec!["::1"], "ssh does not resolve [::1]");
    }

    /// B5. "Permission denied" from anything is taken as "the server wants a password".
    #[test]
    fn review_067_only_a_server_that_takes_a_password_is_asked_for_one() {
        let _g = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // keys only (PasswordAuthentication no): a password can never help
        let d = stand_in("keys-only", "echo 'dev@box: Permission denied (publickey).' >&2; exit 255");
        let keys_only = ssh_install("dev@box", None, |_| {});
        let _ = std::fs::remove_dir_all(&d);
        // signed in fine; the install itself could not write (a read-only home, a full disk)
        let d = stand_in("install-failed", "echo 'Downloading Tern Server for linux-x86_64…'\necho \"mkdir: cannot create directory '/home/dev/.local': Permission denied\" >&2; exit 1");
        let failed_there = ssh_install("dev@box", None, |_| {});
        *TEST_SSH.lock().unwrap() = None; let _ = std::fs::remove_dir_all(&d);
        assert_ne!(keys_only, Err("password".into()), "this server takes keys only: the dialog must not ask for a password");
        assert!(failed_there.as_ref().is_err_and(|e| e.contains("cannot create directory")), "the install's own error is what the user needs: {failed_there:?}");
    }

    /// B2. settings.json is copied whole: a key or a token in its `env`, and helpers that fetch one, are a login.
    #[test]
    fn review_067_the_setup_never_carries_a_key_or_a_token() {
        let h = std::env::temp_dir().join(format!("tern-rv067-key-{}", std::process::id())); let _ = std::fs::remove_dir_all(&h);
        std::fs::create_dir_all(h.join("mac/.claude")).unwrap(); std::fs::create_dir_all(h.join("srv")).unwrap();
        std::fs::write(h.join("mac/.claude/settings.json"), r#"{"model":"opus","apiKeyHelper":"/Users/me/bin/key.sh","awsAuthRefresh":"aws sso login","env":{"ANTHROPIC_API_KEY":"sk-ant-SECRET1","ANTHROPIC_AUTH_TOKEN":"SECRET2","CLAUDE_CODE_OAUTH_TOKEN":"SECRET3","AWS_SECRET_ACCESS_KEY":"SECRET4","GITHUB_TOKEN":"SECRET5","EDITOR":"vim"}}"#).unwrap();
        let files = setup_files(&h.join("mac"));
        let sent = serde_json::to_string(&files).unwrap();
        let r = apply_setup(&h.join("srv"), &files);
        let there = std::fs::read_to_string(h.join("srv/.claude/settings.json")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&h);
        r.unwrap();
        assert!(there.contains("opus"), "the rest of the settings arrive: {there}");
        for secret in ["SECRET1", "SECRET2", "SECRET3", "SECRET4", "SECRET5"] {
            assert!(!sent.contains(secret), "{secret} left this Mac (\"never a login\")");
            assert!(!there.contains(secret), "{secret} is in the server's settings.json, where every member's Claude reads it");
        }
        assert!(!there.contains("apiKeyHelper") && !there.contains("awsAuthRefresh"), "a helper that is a path on this Mac would be Claude's login on the server: {there}");
    }

    /// B6. Skills are folders with scripts and other files: a script must stay runnable, a file that is not text must
    /// arrive (or the user must hear it did not).
    #[test]
    fn review_067_a_skill_arrives_whole() {
        use std::os::unix::fs::PermissionsExt;
        let h = std::env::temp_dir().join(format!("tern-rv067-skill-{}", std::process::id())); let _ = std::fs::remove_dir_all(&h);
        let s = h.join("mac/.claude/skills/pdf"); std::fs::create_dir_all(s.join("scripts")).unwrap(); std::fs::create_dir_all(h.join("srv")).unwrap();
        std::fs::write(s.join("SKILL.md"), "---\nname: pdf\n---\nRun scripts/fill.sh").unwrap();
        std::fs::write(s.join("scripts/fill.sh"), "#!/bin/sh\necho ok\n").unwrap();
        std::fs::set_permissions(s.join("scripts/fill.sh"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::write(s.join("template.pdf"), [0x25u8, 0x50, 0x44, 0x46, 0xff, 0xfe, 0x00, 0x80]).unwrap();
        let files = setup_files(&h.join("mac"));
        let names: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        let r = apply_setup(&h.join("srv"), &files);
        let d = h.join("srv/.claude/skills/pdf");
        let mode = std::fs::metadata(d.join("scripts/fill.sh")).map(|m| m.permissions().mode() & 0o111).unwrap_or(0);
        let bin = d.join("template.pdf").exists();
        let _ = std::fs::remove_dir_all(&h);
        r.unwrap();
        assert!(names.contains(&"skills/pdf/SKILL.md".to_string()), "{names:?}");
        assert!(mode != 0, "scripts/fill.sh is no longer runnable on the server (mode bits {mode:o}): the skill's own instructions fail there");
        assert!(bin, "template.pdf (not text) was left out without a word: sent {names:?}");
    }
}

/// Re-check of 0.6.7 (plans/review-0.6.7.md, "Re-check").
#[cfg(test)]
mod recheck_067 {
    use super::*;
    /// N2. Linked folders are followed now. A skills folder linked to a repository brings every file of it: once the
    /// 16 MB are full each further file is named in "Not copied" as "(too large)", one by one, and the whole list is
    /// shown in one flash (and given to Claude as the tool's answer).
    #[test]
    fn recheck_067_what_was_not_copied_is_said_in_a_few_words() {
        let h = std::env::temp_dir().join(format!("tern-rc067-big-{}", std::process::id())); let _ = std::fs::remove_dir_all(&h);
        let repo = h.join("repo/node_modules"); std::fs::create_dir_all(&repo).unwrap(); std::fs::create_dir_all(h.join("mac/.claude/skills")).unwrap();
        for i in 0..3000 { std::fs::write(repo.join(format!("module-{i:04}.js")), vec![b'x'; 8_000]).unwrap(); } // 24 MB
        std::os::unix::fs::symlink(h.join("repo"), h.join("mac/.claude/skills/mine")).unwrap();
        let (files, skipped) = setup_files_ex(&h.join("mac"));
        let _ = std::fs::remove_dir_all(&h);
        let said = skipped.join("; ");
        assert!(files.len() < 2200, "{} files", files.len());
        assert!(skipped.len() <= 20 && said.len() <= 1500, "{} things named as not copied, {} characters in one flash: {}…", skipped.len(), said.len(), said.chars().take(160).collect::<String>());
    }
}
