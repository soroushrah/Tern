//! Backend helpers reused from today's Tern (src-tauri), copied at build time by build.rs without the Tauri wrappers:
//! worktrees and checkpoints (agents.rs), slash commands, past sessions, transcripts and rewind (extras.rs).
#![allow(dead_code)]
pub mod agents { include!(concat!(env!("OUT_DIR"), "/agents.rs")); }
pub mod claude_files { include!(concat!(env!("OUT_DIR"), "/claude_files.rs")); }
pub mod run { include!(concat!(env!("OUT_DIR"), "/run.rs")); }
pub mod formatters { include!(concat!(env!("OUT_DIR"), "/formatters.rs")); }
pub mod search { include!(concat!(env!("OUT_DIR"), "/search.rs")); }
pub use claude_files::{Hist, Slash};

/// A project's files as search lists them (findex's scope rules; `include_ignored`: an older device's "Include vendor &
/// ignored files", now the libraries too).
pub fn walk(root: &str, include_ignored: bool) -> impl Iterator<Item = ignore::DirEntry> {
    let sc = super::findex::Scope::of_old(include_ignored);
    super::findex::walkers(std::path::Path::new(root), root, sc, |_| true).into_iter().flat_map(|b| b.build().flatten())
}
pub fn search_files(root: &str, limit: usize) -> Vec<String> {
    if let Some((id, _)) = super::remote::split(root) { return super::remote::call_as::<Vec<String>>(root, "files", serde_json::json!({"root": root, "limit": limit})).unwrap_or_default().into_iter().map(|p| super::remote::join(id, &p)).collect() }
    let mut out = Vec::new();
    for e in walk(root, false) { if e.file_type().map(|t| t.is_file()).unwrap_or(false) { out.push(e.path().to_string_lossy().to_string()); if out.len() >= limit { break; } } }
    out
}
pub fn slash(root: &str) -> Vec<Slash> { if super::remote::is_remote(root) { return super::remote::call_as(root, "slash", serde_json::json!({"root": root})).unwrap_or_default() } claude_files::slash_commands_impl(root, &crate::backend::extras::claude_home()) }
pub fn history(root: &str) -> Vec<Hist> { if super::remote::is_remote(root) { return super::remote::call_as(root, "history", serde_json::json!({"root": root})).unwrap_or_default() } claude_files::history_impl(root, &crate::backend::extras::claude_home()) }
pub fn transcript(root: &str, id: &str) -> Vec<String> { if super::remote::is_remote(root) { return super::remote::call_as(root, "transcript", serde_json::json!({"root": root, "id": id})).unwrap_or_default() } claude_files::claude_transcript(root.into(), id.into()) }
pub fn rewind(root: &str, id: &str, keep: usize) -> Result<String, String> { if super::remote::is_remote(root) { return super::remote::call_as(root, "rewind", serde_json::json!({"root": root, "id": id, "keep": keep})) } claude_files::rewind_impl(root, &crate::backend::extras::claude_home(), id, keep) }

/// The chat's `!command`: run it in a folder, output capped, killed after 60 s (extras.rs shell_exec).
pub fn shell_exec(cwd: &str, cmd: &str) -> Result<String, String> {
    if super::remote::is_remote(cwd) { return super::remote::call_as(cwd, "shell", serde_json::json!({"cwd": cwd, "cmd": cmd})) }
    shell_exec_in(cwd, cmd, crate::backend::claude_dir())
}
/// shell_exec on this machine, with the folder of Claude Code to put first on PATH (a test gives its own).
fn shell_exec_in(cwd: &str, cmd: &str, claude_dir: Option<String>) -> Result<String, String> {
    use std::process::{Command, Stdio};
    // `claude` works here as in the person's terminal, whatever their shell files do (after the profile ran)
    let cmd = match claude_dir { Some(d) => format!("PATH='{}':\"$PATH\"; export PATH; {cmd}", d.replace('\'', "'\\''")), None => cmd.to_string() };
    let mut c = Command::new(super::fsx::login_shell()).args(["-lc", &cmd]).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| e.to_string())?;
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
    #[cfg(target_os = "macos")] {
        let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
        let _ = std::process::Command::new("osascript").args(["-e", &format!("display notification \"{}\" with title \"{}\"", esc(body), esc(title))]).spawn();
    }
    // Linux: the desktop's notifications when there is a desktop (a server has none: nothing to show)
    #[cfg(not(target_os = "macos"))] { let _ = std::process::Command::new("notify-send").args([title, body]).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn(); }
}

// The same helpers for a folder here or on another Mac (tern://): the other Mac runs them and answers.
/// Search everywhere's index: the files, and the symbols (as JSON).
pub fn index(root: &str, include: bool) -> (Vec<String>, Vec<serde_json::Value>) {
    if let Some((id, _)) = super::remote::split(root) {
        let v = super::remote::call(root, "index", serde_json::json!({"root": root, "include": include})).unwrap_or_default();
        let files = v["files"].as_array().map(|a| a.iter().filter_map(|x| x.as_str()).map(|p| super::remote::join(id, p)).collect()).unwrap_or_default();
        let syms = super::remote::rejoin(id, v["syms"].clone()).as_array().cloned().unwrap_or_default();
        return (files, syms)
    }
    let files: Vec<String> = search::walk(root, include).filter(|e| e.file_type().is_some_and(|t| t.is_file())).map(|e| e.path().to_string_lossy().to_string()).take(200_000).collect();
    let syms = futures::executor::block_on(search::index_symbols(root.to_string(), Some(include)));
    (files, syms.iter().filter_map(|s| serde_json::to_value(s).ok()).collect())
}
pub fn symbols(root: &str) -> Vec<serde_json::Value> {
    if super::remote::is_remote(root) { return index(root, false).1 }
    futures::executor::block_on(search::index_symbols(root.to_string(), Some(false))).iter().filter_map(|x| serde_json::to_value(x).ok()).collect()
}
pub fn search_text(root: &str, q: &str, case: bool, limit: usize, include: bool) -> Vec<serde_json::Value> {
    if let Some((id, _)) = super::remote::split(root) { return super::remote::rejoin(id, super::remote::call(root, "search_text", serde_json::json!({"root": root, "q": q, "case": case, "limit": limit, "include": include})).unwrap_or_default()).as_array().cloned().unwrap_or_default() }
    search::search_text_impl(root, q, case, limit, include).iter().filter_map(|h| serde_json::to_value(h).ok()).collect()
}
pub fn checkpoint_create(cwd: String, label: String) -> Option<String> {
    if super::remote::is_remote(&cwd) { return super::remote::call_as::<Option<String>>(&cwd, "checkpoint_create", serde_json::json!({"cwd": cwd, "label": label})).ok().flatten() }
    agents::checkpoint_create(cwd, label)
}
pub fn checkpoint_restore(cwd: String, sha: String) -> Result<String, String> {
    if super::remote::is_remote(&cwd) { return super::remote::call_as(&cwd, "checkpoint_restore", serde_json::json!({"cwd": cwd, "sha": sha})) }
    agents::checkpoint_restore(cwd, sha)
}
pub fn checkpoint_files(cwd: String, before: String, after: Option<String>) -> Result<Vec<agents::Change>, String> {
    if super::remote::is_remote(&cwd) { return super::remote::call_as(&cwd, "checkpoint_files", serde_json::json!({"cwd": cwd, "before": before, "after": after})) }
    agents::checkpoint_files(cwd, before, after)
}
/// (0.11.0) A name given in Tern is Claude Code's name too: the line Claude Code's own /rename writes in the
/// conversation's transcript ({"type":"custom-title"…}), so `claude --resume`, VS Code and Tern show the same name.
/// Only into a transcript that is there (this machine's).
pub fn claude_title(cwd: &str, id: &str, title: &str) {
    if super::remote::is_remote(cwd) || id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return }
    let p = crate::backend::extras::project_dir(cwd, &crate::backend::extras::claude_home()).join(format!("{id}.jsonl"));
    if !p.is_file() { return }
    let line = serde_json::json!({"type": "custom-title", "customTitle": title, "sessionId": id}).to_string();
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open(&p) { let _ = writeln!(f, "{line}"); }
}
/// (0.11.0) A changed file in the commit dialog: ticked or not, and who changed it when that is another person.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
pub struct CommitFile { pub path: String, pub code: String, pub ticked: bool, #[serde(default)] pub by: String,
    /// a rename's old path (committed with it, so the rename is whole)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub orig: String }
/// (0.11.0) What Commit offers, as JetBrains, GitHub Desktop and Fork do: every changed file with a tick. New
/// (untracked) files start unticked; when something is staged, the staged files are what is ticked.
pub fn commit_plan(root: &str) -> Result<Vec<CommitFile>, String> {
    if super::remote::is_remote(root) {
        let v: Vec<CommitFile> = super::remote::call_as(root, "commit_plan", serde_json::json!({"root": super::remote::split(root).map(|x| x.1).unwrap_or(root)}))?;
        let id = super::remote::split(root).map(|x| x.0.to_string()).unwrap_or_default();
        return Ok(v.into_iter().map(|f| CommitFile { path: super::remote::join(&id, &f.path), orig: if f.orig.is_empty() { String::new() } else { super::remote::join(&id, &f.orig) }, ..f }).collect())
    }
    commit_plan_here(root)
}
pub fn commit_plan_here(root: &str) -> Result<Vec<CommitFile>, String> {
    let raw = super::fsx::git(root, &["status", "--porcelain=v1", "-z", "-uall"])?;
    let top = super::fsx::git(root, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
    let base = if top.trim().is_empty() { std::path::PathBuf::from(root) } else { std::path::PathBuf::from(top.trim()) };
    let mut out: Vec<(CommitFile, bool)> = vec![];
    let mut parts = raw.split('\0').filter(|s| !s.is_empty());
    while let Some(p) = parts.next() {
        if p.len() < 4 { continue }
        let (xy, path) = (&p[..2], &p[3..]);
        let (x, y) = (xy.chars().next().unwrap_or(' '), xy.chars().nth(1).unwrap_or(' '));
        let orig = if x == 'R' || x == 'C' { parts.next().map(|o| base.join(o).to_string_lossy().to_string()).unwrap_or_default() } else { String::new() };
        let code = if xy == "??" { "?" } else if x == 'A' || y == 'A' { "A" } else if x == 'D' || y == 'D' { "D" } else if x == 'R' { "R" } else { "M" };
        let staged = x != ' ' && x != '?';
        out.push((CommitFile { path: base.join(path).to_string_lossy().to_string(), code: code.into(), ticked: code != "?", by: String::new(), orig: if x == 'R' { orig } else { String::new() } }, staged));
    }
    if out.iter().any(|(_, s)| *s) { for (f, s) in out.iter_mut() { f.ticked = *s; } }
    Ok(out.into_iter().map(|x| x.0).collect())
}
/// (0.11.0) Commit only these files (new ones added first); with `amend`, the last commit is changed instead.
pub fn commit_files(root: &str, msg: &str, files: &[String], amend: bool) -> Result<(), String> {
    if super::remote::is_remote(root) {
        let host = |p: &str| super::remote::split(p).map(|x| x.1.to_string()).unwrap_or(p.to_string());
        return super::remote::call(root, "commit_files", serde_json::json!({"root": host(root), "msg": msg, "files": files.iter().map(|f| host(f)).collect::<Vec<_>>(), "amend": amend})).map(|_| ())
    }
    commit_files_here(root, msg, files, amend)
}
pub fn commit_files_here(root: &str, msg: &str, files: &[String], amend: bool) -> Result<(), String> {
    if files.is_empty() && !amend { return Err("Tick at least one file".into()) }
    if files.iter().any(|f| f.split('/').any(|c| c == "..")) { return Err("Not a file of this project".into()) }
    // added first (new files too); a rename's old path is in neither the folder nor the index: nothing to add for it
    if !files.is_empty() { let there: Vec<&str> = files.iter().map(|s| s.as_str()).filter(|f| std::path::Path::new(root).join(f).exists() || std::path::Path::new(f).exists()).collect(); if !there.is_empty() { let mut a = vec!["add", "-A", "--"]; a.extend(there); super::fsx::git(root, &a)?; } }
    let mut c = vec!["commit", "-m", msg];
    if amend { c.push("--amend"); }
    if !files.is_empty() { c.push("--only"); c.push("--"); c.extend(files.iter().map(|s| s.as_str())); }
    super::fsx::git(root, &c).map(|_| ())
}
pub fn commit(root: &str, msg: &str) -> Result<(), String> {
    if super::remote::is_remote(root) { return super::remote::call(root, "commit", serde_json::json!({"root": root, "msg": msg})).map(|_| ()) }
    super::fsx::git(root, &["add", "-A"]).and_then(|_| super::fsx::git(root, &["commit", "-m", msg])).map(|_| ())
}

#[cfg(test)]
mod tests {
    /// `claude` in a command (Account, /doctor) is found even when the shell's own PATH lacks its folder, as on a Mac
    /// or Linux server where only .zshrc / .bashrc adds it. Uses a fake claude in a fresh folder: never the machine's.
    #[cfg(unix)]
    #[test]
    fn shell_exec_finds_claude_off_path() {
        use std::os::unix::fs::PermissionsExt;
        // its own fake, passed in: nothing the other tests (running at the same time) see is changed
        let d = std::env::temp_dir().join(format!("tern-fake-claude {}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let b = d.join("claude");
        std::fs::write(&b, "#!/bin/sh\necho \"fake-claude $*\"\n").unwrap();
        std::fs::set_permissions(&b, std::fs::Permissions::from_mode(0o755)).unwrap();
        let out = super::shell_exec_in(&std::env::temp_dir().to_string_lossy(), "claude auth status 2>&1", Some(d.to_string_lossy().to_string()));
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(out.unwrap().trim(), "fake-claude auth status");
    }
}
