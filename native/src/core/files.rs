//! Backend helpers reused from today's Tern (src-tauri), copied at build time by build.rs without the Tauri wrappers:
//! worktrees and checkpoints (agents.rs), slash commands, past sessions, transcripts and rewind (extras.rs).
#![allow(dead_code)]
pub mod agents { include!(concat!(env!("OUT_DIR"), "/agents.rs")); }
pub mod claude_files { include!(concat!(env!("OUT_DIR"), "/claude_files.rs")); }
pub mod run { include!(concat!(env!("OUT_DIR"), "/run.rs")); }
pub mod jbkeymap { include!(concat!(env!("OUT_DIR"), "/keymap.rs")); }
pub mod formatters { include!(concat!(env!("OUT_DIR"), "/formatters.rs")); }
pub mod search { include!(concat!(env!("OUT_DIR"), "/search.rs")); }
pub use claude_files::{Hist, Slash};

const NEVER_INDEX: [&str; 8] = [".git", "node_modules", "target", "dist", "build", ".next", ".idea", ".DS_Store"];
pub fn walk(root: &str, include_ignored: bool) -> impl Iterator<Item = ignore::DirEntry> {
    let mut b = ignore::WalkBuilder::new(root);
    b.hidden(false);
    if include_ignored { b.standard_filters(false); }
    b.filter_entry(|e| !NEVER_INDEX.iter().any(|n| e.file_name() == *n)).build().flatten()
}
pub fn search_files(root: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    for e in walk(root, false) { if e.file_type().map(|t| t.is_file()).unwrap_or(false) { out.push(e.path().to_string_lossy().to_string()); if out.len() >= limit { break; } } }
    out
}
pub fn slash(root: &str) -> Vec<Slash> { claude_files::slash_commands_impl(root, &crate::backend::extras::home()) }
pub fn history(root: &str) -> Vec<Hist> { claude_files::history_impl(root, &crate::backend::extras::home()) }
pub fn transcript(root: &str, id: &str) -> Vec<String> { claude_files::claude_transcript(root.into(), id.into()) }
pub fn rewind(root: &str, id: &str, keep: usize) -> Result<String, String> { claude_files::rewind_impl(root, &crate::backend::extras::home(), id, keep) }

/// The chat's `!command`: run it in a folder, output capped, killed after 60 s (extras.rs shell_exec).
pub fn shell_exec(cwd: &str, cmd: &str) -> Result<String, String> {
    use std::process::{Command, Stdio};
    let mut c = Command::new("/bin/zsh").args(["-lc", cmd]).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
    let t0 = std::time::Instant::now();
    loop {
        if c.try_wait().map_err(|e| e.to_string())?.is_some() { break; }
        if t0.elapsed().as_secs() > 60 { let _ = c.kill(); break; }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    let o = c.wait_with_output().map_err(|e| e.to_string())?;
    let mut t = String::from_utf8_lossy(&o.stdout).to_string(); t.push_str(&String::from_utf8_lossy(&o.stderr));
    if t.len() > 60000 { t.truncate(60000); t.push_str("\n… output truncated"); }
    Ok(t)
}

/// macOS Dictation in the focused text box (Edit → Start Dictation), like the mic button today.
pub fn start_dictation() {
    #[cfg(target_os = "macos")]
    unsafe {
        use objc2::runtime::AnyObject;
        use objc2::{class, msg_send, sel};
        let ns_app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
        let none: *mut AnyObject = std::ptr::null_mut();
        let _: bool = msg_send![ns_app, sendAction: sel!(startDictation:), to: none, from: none];
    }
}

/// A desktop notification (run.rs notify), used when Claude finishes or needs you while Tern is in the background.
pub fn notify(title: &str, body: &str) {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
    let _ = std::process::Command::new("osascript").args(["-e", &format!("display notification \"{}\" with title \"{}\"", esc(body), esc(title))]).spawn();
}
