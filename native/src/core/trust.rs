//! Folder trust: until Claude Code has been told once that a folder is trusted, it runs there but turns off the
//! folder's own allow rules, plugins and hooks ("…has not been trusted. Run Claude Code interactively here once and
//! accept the trust dialog"). On your click, Tern opens Claude Code's own trust question for the folder in the
//! background and answers "Yes, I trust this folder", so Claude Code saves it itself (its config is never edited here).
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Claude Code's word (stderr) that the folder is not trusted yet.
pub fn is_untrusted_notice(text: &str) -> bool {
    let t = text.to_lowercase();
    t.contains("has not been trusted") || t.contains("accept the trust dialog") || t.contains("accept the trust prompt")
}

fn strip(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let mut out = String::with_capacity(s.len()); let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\x1b' {
            if it.peek() == Some(&'[') { it.next(); while let Some(&d) = it.peek() { it.next(); if ('@'..='~').contains(&d) { break } } }
            else if it.peek() == Some(&']') { while let Some(d) = it.next() { if d == '\x07' { break } if d == '\x1b' { it.next(); break } } }
            else { it.next(); }
        } else { out.push(c); }
    }
    out
}
/// The screen as letters only (no spaces, lower case): drawing codes and layout do not matter.
fn flat(b: &[u8]) -> String { strip(b).chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase() }
/// The trust question with its two answers, fully drawn. Claude Code words it in two ways: a new folder ("No, exit"), and
/// one below a folder already trusted ("An earlier yes doesn't cover it", "No, continue without its permissions"); the
/// other answer is "Yes, I trust this folder" or "…this repository".
pub fn is_trust_question(f: &str) -> bool { f.contains("yes,itrustthis") && (f.contains("no,exit") || f.contains("no,continue")) }
/// "Yes, I trust this folder" is the selected answer (the pointer is on it).
pub fn yes_selected(f: &str) -> bool { f.rfind("❯yes,itrust").is_some_and(|y| f.rfind("❯no,").is_none_or(|n| y > n)) }

fn real(p: &std::path::Path) -> std::path::PathBuf { std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf()) }
/// The folder Claude Code keeps the trust of `cwd` under (checked with 2.1.354): its repository's top folder, for a
/// worktree the main checkout's, for a submodule its own; without git the folder itself. A trusted folder above does
/// not count: Claude Code runs there without the folder's own allow rules, plugins and hooks.
fn trust_key(cwd: &str) -> std::path::PathBuf {
    let cwd = real(std::path::Path::new(cwd));
    for d in cwd.ancestors() {
        let g = d.join(".git");
        if g.is_dir() { return d.to_path_buf() }
        let Some(dir) = std::fs::read_to_string(&g).ok().and_then(|t| t.trim().strip_prefix("gitdir:").map(|x| d.join(x.trim()))) else { continue };
        // a worktree's git folder names the main one ("commondir"); a submodule's has none
        let main = std::fs::read_to_string(dir.join("commondir")).ok().map(|c| real(&dir.join(c.trim())));
        return main.filter(|m| m.file_name().is_some_and(|n| n == ".git")).and_then(|m| m.parent().map(|p| p.to_path_buf())).unwrap_or_else(|| d.to_path_buf());
    }
    cwd
}
fn entry(home: &str, folder: &std::path::Path) -> bool {
    let Ok(t) = std::fs::read_to_string(std::path::Path::new(home).join(".claude.json")) else { return false };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { return false };
    v["projects"][folder.to_string_lossy().as_ref()]["hasTrustDialogAccepted"].as_bool() == Some(true)
}
/// Whether Claude Code has this folder as trusted, read from its config (never written here).
fn is_trusted(home: &str, cwd: &str) -> bool { entry(home, &trust_key(cwd)) }

/// Trust a folder the way Claude Code asks for: its trust question, answered Yes. A folder on another Mac is trusted there.
pub fn trust_folder(cwd: &str) -> Result<(), String> {
    if super::remote::is_remote(cwd) { return super::remote::call(cwd, "trust", serde_json::json!({ "cwd": cwd })).map(|_| ()) }
    trust_with(&crate::backend::claude_bin(), &crate::backend::extras::claude_home(), cwd, Duration::from_secs(40))
}
fn trust_with(claude: &str, home: &str, cwd: &str, limit: Duration) -> Result<(), String> {
    if is_trusted(home, cwd) { return Ok(()) }
    if trust_key(cwd) == real(std::path::Path::new(home)) { return Err("Claude Code trusts the home folder for one session only: open a project's folder".into()) }
    // an older Claude Code may keep the answer under the folder itself, inside a repository too
    let own = real(std::path::Path::new(cwd)); let had = entry(home, &own);
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    let pair = native_pty_system().openpty(PtySize { rows: 40, cols: 120, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
    let mut c = CommandBuilder::new(claude);
    c.cwd(cwd); c.env("HOME", home); c.env("TERM", "xterm-256color"); c.env("PATH", crate::backend::extras::full_path());
    // like a terminal you opened yourself (not a session started by another Claude)
    for k in ["CLAUDECODE", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SESSION_ID", "AI_AGENT"] { c.env_remove(k); }
    let mut child = pair.slave.spawn_command(c).map_err(|e| format!("Could not start Claude Code: {e}"))?;
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let mut w = pair.master.take_writer().map_err(|e| e.to_string())?;
    let screen = Arc::new(Mutex::new(Vec::<u8>::new()));
    { let s = screen.clone(); std::thread::spawn(move || { let mut b = [0u8; 8192]; while let Ok(n) = reader.read(&mut b) { if n == 0 { break } s.lock().unwrap().extend_from_slice(&b[..n]); } }); }
    let t0 = Instant::now();
    let mut from = 0usize; let mut moves = 0; let mut answered = false;
    let result = loop {
        std::thread::sleep(Duration::from_millis(250));
        if answered && (is_trusted(home, cwd) || (!had && entry(home, &own))) { break Ok(()) }
        if t0.elapsed() > limit { break Err(if answered { "Claude Code did not save the answer".into() } else { "Claude Code did not ask about the folder (it may need you to sign in: run claude in Tern's terminal)".into() }) }
        if answered { continue }
        let s = screen.lock().unwrap().clone();
        let fresh = flat(&s[from.min(s.len())..]);
        if !is_trust_question(&flat(&s)) { continue }
        if !is_trust_question(&fresh) && moves == 0 { continue }
        if yes_selected(&fresh) || (moves == 0 && yes_selected(&flat(&s))) { let _ = w.write_all(b"\r"); let _ = w.flush(); answered = true; continue }
        // move to "Yes" (checked on the screen before Enter, so "No, exit" is never chosen)
        if moves >= 3 { break Err("Could not find \"Yes, I trust this folder\" in Claude Code's question".into()) }
        from = s.len(); let _ = w.write_all(b"\x1b[B"); let _ = w.flush(); moves += 1;
        std::thread::sleep(Duration::from_millis(300));
    };
    let _ = child.kill();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_trust_question_and_its_answers_are_read_from_the_screen() {
        // Claude Code 2.1.341's question, as drawn (codes and all)
        let q = "Quick safety check: Is this a project you created or one you trust? \x1b[2m\n ❯ No, exit \x1b[0m\n Yes, I trust this folder\n enter to confirm";
        let f = flat(q.as_bytes());
        assert!(is_trust_question(&f) && !yes_selected(&f), "No is selected at first");
        let moved = flat(" No, exit \n ❯ Yes, I trust this folder ".as_bytes());
        assert!(yes_selected(&moved));
        // 2.1.354 below a trusted folder, and in a repository
        let q = flat(" Trust this folder?\n An earlier yes doesn't cover it.\n ❯ No, continue without its permissions\n   Yes, I trust this folder".as_bytes());
        assert!(is_trust_question(&q) && !yes_selected(&q));
        assert!(is_trust_question(&flat(" Trust this repository?\n ❯ No, exit\n   Yes, I trust this repository".as_bytes())));
        assert!(yes_selected(&flat("   No, continue without its permissions\n ❯ Yes, I trust this repository".as_bytes())));
        assert!(is_untrusted_notice("Ignoring 1 permissions.allow entry from .claude/settings.json: this workspace has not been trusted. Run Claude Code interactively here once and accept the trust dialog"));
        assert!(is_untrusted_notice("An earlier Yes doesn't cover this folder, so its allow rules, project plugins and agent hooks are off. If you trust it, run claude here once and accept the trust prompt."));
        assert!(!is_untrusted_notice("Error: rate limited"));
    }
    fn temp(name: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("tern-trust-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); real(&d) }
    fn config(home: &std::path::Path, trusted: &[(&std::path::Path, bool)]) {
        let p: serde_json::Map<String, serde_json::Value> = trusted.iter().map(|(p, t)| (p.to_string_lossy().to_string(), serde_json::json!({ "hasTrustDialogAccepted": t }))).collect();
        // (the real one: past its first-run screens, with a key that is not one)
        std::fs::write(home.join(".claude.json"), serde_json::json!({ "hasCompletedOnboarding": true, "theme": "dark", "customApiKeyResponses": { "approved": ["fake-000000000000000"], "rejected": [] }, "projects": p }).to_string()).unwrap();
    }
    /// The owner's case: home is trusted, the project and its parent are not. Only the folder's own entry counts.
    #[test]
    fn a_trusted_folder_above_is_not_this_folders_trust() {
        let home = temp("key"); let h = home.to_string_lossy().to_string();
        let p = home.join("w/p"); std::fs::create_dir_all(p.join("sub")).unwrap();
        let s = |p: &std::path::Path| p.to_string_lossy().to_string();
        config(&home, &[(&home, true), (&home.join("w"), true), (&p, false)]);
        assert!(!is_trusted(&h, &s(&p)));
        config(&home, &[(&p, true)]);
        assert!(is_trusted(&h, &s(&p)) && !is_trusted(&h, &s(&p.join("sub"))), "without git, each folder has its own");
        // a repository: its top folder's entry covers its folders and its worktrees, not a submodule
        std::fs::create_dir_all(p.join(".git/worktrees/wt")).unwrap(); std::fs::write(p.join(".git/worktrees/wt/commondir"), "../..\n").unwrap();
        let wt = home.join("wt"); std::fs::create_dir_all(&wt).unwrap(); std::fs::write(wt.join(".git"), format!("gitdir: {}\n", s(&p.join(".git/worktrees/wt")))).unwrap();
        std::fs::create_dir_all(p.join(".git/modules/m")).unwrap(); std::fs::create_dir_all(p.join("m")).unwrap(); std::fs::write(p.join("m/.git"), "gitdir: ../.git/modules/m\n").unwrap();
        assert!(is_trusted(&h, &s(&p.join("sub"))) && is_trusted(&h, &s(&wt)) && !is_trusted(&h, &s(&p.join("m"))));
        config(&home, &[(&wt, true)]);
        assert!(!is_trusted(&h, &s(&wt)), "a worktree's own entry is not read by Claude Code");
        let _ = std::fs::remove_dir_all(&home);
    }
    /// A Claude Code that asks as the real one does below a trusted folder and saves a while after the answer: Tern says
    /// trusted only once it is saved; one that asks nothing, or never saves, is an error, whatever is trusted above.
    #[test]
    fn trusted_only_once_claude_code_saved_it() {
        let home = temp("ask"); let h = home.to_string_lossy().to_string();
        let p = home.join("p"); std::fs::create_dir_all(&p).unwrap(); let ps = p.to_string_lossy().to_string();
        let fake = |name: &str, body: &str| { let f = home.join(name); std::fs::write(&f, format!("#!/bin/sh\n{body}\n")).unwrap(); use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).unwrap(); f.to_string_lossy().to_string() };
        let ask = "stty raw -echo\nprintf ' Trust this folder?\\r\\n ❯ No, continue without its permissions\\r\\n   Yes, I trust this folder\\r\\n'\ndd bs=1 count=3 >/dev/null 2>&1\nprintf '   No, continue without its permissions\\r\\n ❯ Yes, I trust this folder\\r\\n'\ndd bs=1 count=1 >/dev/null 2>&1\n";
        let saves = fake("saves", &format!("{ask}sleep 1\nprintf '{{\"projects\":{{\"%s\":{{\"hasTrustDialogAccepted\":true}}}}}}' \"$(pwd -P)\" > \"$HOME/.claude.json\"\nsleep 30"));
        let forgets = fake("forgets", &format!("{ask}sleep 30"));
        let silent = fake("silent", "sleep 30");
        config(&home, &[(&home, true), (&p, false)]);
        assert!(trust_with(&silent, &h, &ps, Duration::from_secs(2)).unwrap_err().contains("did not ask"));
        assert!(trust_with(&forgets, &h, &ps, Duration::from_secs(4)).unwrap_err().contains("did not save"));
        assert!(!is_trusted(&h, &ps));
        trust_with(&saves, &h, &ps, Duration::from_secs(20)).unwrap();
        assert!(is_trusted(&h, &ps), "saved before Claude Code is stopped");
        config(&home, &[]);
        assert!(trust_with(&silent, &h, &h, Duration::from_secs(2)).unwrap_err().contains("home folder"));
        let _ = std::fs::remove_dir_all(&home);
    }
    /// The real Claude Code with a home folder of its own (TERN_LIVE=<path of claude>; nothing of yours is read or changed).
    #[test]
    #[ignore]
    fn live_a_folder_below_a_trusted_one_is_trusted_through_claude_codes_question() {
        let Ok(claude) = std::env::var("TERN_LIVE") else { return };
        unsafe { std::env::set_var("ANTHROPIC_API_KEY", "sk-ant-fake-000000000000000"); std::env::set_var("ANTHROPIC_BASE_URL", "http://127.0.0.1:9"); }
        for above in [false, true] {
            let home = temp("live"); let h = home.to_string_lossy().to_string(); let p = home.join("w/p");
            std::fs::create_dir_all(p.join(".claude")).unwrap(); std::fs::write(p.join(".claude/settings.json"), r#"{"permissions":{"allow":["Bash(ls:*)"]}}"#).unwrap();
            config(&home, &[(&home, above)]);
            trust_with(&claude, &h, &p.to_string_lossy(), Duration::from_secs(40)).unwrap();
            assert!(is_trusted(&h, &p.to_string_lossy()), "saved by Claude Code itself");
            let _ = std::fs::remove_dir_all(&home);
        }
    }
}
