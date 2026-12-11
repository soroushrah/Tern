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
/// The trust question with its two answers, fully drawn.
pub fn is_trust_question(f: &str) -> bool { f.contains("youtrust") && f.contains("no,exit") && f.contains("yes,itrust") }
/// "Yes, I trust this folder" is the selected answer (the pointer is on it).
pub fn yes_selected(f: &str) -> bool { f.rfind("❯yes,itrust").is_some_and(|y| f.rfind("❯no,exit").is_none_or(|n| y > n)) }

/// Whether Claude Code has this folder (or a folder above it) as trusted, read from its config (never written here).
pub fn is_trusted(cwd: &str) -> bool {
    let Ok(t) = std::fs::read_to_string(std::path::Path::new(&std::env::var("HOME").unwrap_or_default()).join(".claude.json")) else { return false };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { return false };
    let real = std::fs::canonicalize(cwd).map(|p| p.to_string_lossy().to_string()).unwrap_or(cwd.to_string());
    let mut p = Some(std::path::Path::new(&real));
    while let Some(d) = p { if v["projects"][d.to_string_lossy().as_ref()]["hasTrustDialogAccepted"].as_bool() == Some(true) { return true } p = d.parent(); }
    false
}

/// Trust a folder the way Claude Code asks for: its trust question, answered Yes. A folder on another Mac is trusted there.
pub fn trust_folder(cwd: &str) -> Result<(), String> {
    if super::remote::is_remote(cwd) { return super::remote::call(cwd, "trust", serde_json::json!({ "cwd": cwd })).map(|_| ()) }
    use portable_pty::{native_pty_system, CommandBuilder, PtySize};
    let pair = native_pty_system().openpty(PtySize { rows: 40, cols: 120, pixel_width: 0, pixel_height: 0 }).map_err(|e| e.to_string())?;
    let mut c = CommandBuilder::new(crate::backend::claude_bin());
    c.cwd(cwd); c.env("TERM", "xterm-256color"); c.env("PATH", crate::backend::extras::full_path());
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
        if answered && is_trusted(cwd) { break Ok(()) }
        if t0.elapsed() > Duration::from_secs(40) { break Err(if answered { "Claude Code did not save the answer".into() } else { "Claude Code did not ask about the folder (it may need you to sign in: run claude in Tern's terminal)".into() }) }
        if answered { continue }
        let s = screen.lock().unwrap().clone();
        let fresh = flat(&s[from.min(s.len())..]);
        // no question at all: it was trusted already (by a folder above)
        if !is_trust_question(&flat(&s)) { if t0.elapsed() > Duration::from_secs(8) && is_trusted(cwd) { break Ok(()) } continue }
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
        assert!(is_untrusted_notice("Ignoring 1 permissions.allow entry from .claude/settings.json: this workspace has not been trusted. Run Claude Code interactively here once and accept the trust dialog"));
        assert!(is_untrusted_notice("An earlier Yes doesn't cover this folder, so its allow rules, project plugins and agent hooks are off. If you trust it, run claude here once and accept the trust prompt."));
        assert!(!is_untrusted_notice("Error: rate limited"));
    }
    /// The real Claude Code: a new folder is not trusted; Trust this folder makes it trusted (TERN_LIVE).
    #[test]
    #[ignore]
    fn live_a_new_folder_is_trusted_through_claude_codes_question() {
        if std::env::var("TERN_LIVE").is_err() { return }
        let d = std::env::temp_dir().join(format!("tern-trust-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let p = d.to_string_lossy().to_string();
        assert!(!is_trusted(&p), "a new folder");
        trust_folder(&p).unwrap();
        assert!(is_trusted(&p), "trusted by Claude Code itself");
        let _ = std::fs::remove_dir_all(&d);
    }
}
