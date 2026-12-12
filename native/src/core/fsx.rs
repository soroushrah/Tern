//! Files and git, ported from src-tauri/src/lib.rs (list_dir_impl, read_file_impl, write_file, parse_porcelain, git).
use std::{fs, path::{Path, PathBuf}, process::Command};

const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub name: String, pub path: String, pub is_dir: bool }

fn is_hidden_entry(name: &str) -> bool { name == ".git" || name == ".DS_Store" }

pub fn list_dir(path: &Path) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for e in fs::read_dir(path).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().to_string();
        if is_hidden_entry(&name) { continue }
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        out.push(Entry { name, path: e.path().to_string_lossy().to_string(), is_dir });
    }
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

pub fn read_file(path: &Path) -> Result<String, String> {
    if super::remote::is_remote(&path.to_string_lossy()) { return Err("on the other Mac".into()) }
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES { return Err("File is larger than 5 MB".into()) }
    String::from_utf8(fs::read(path).map_err(|e| e.to_string())?).map_err(|_| "Binary or non-UTF-8 file".into())
}

pub fn write_file(path: &str, content: &str) -> Result<(), String> {
    // a file on another Mac: sent there (a failure is reported when the answer comes)
    if super::remote::is_remote(path) { super::remote::write_async(path, content); return Ok(()) }
    if let Some(d) = Path::new(path).parent() { let _ = fs::create_dir_all(d); }
    fs::write(path, content).map_err(|e| e.to_string())
}

/// Parses `git status --porcelain=v1 -z` output into (absolute path, code M/A/D/R/?).
pub fn parse_porcelain(root: &Path, raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut parts = raw.split('\0').filter(|s| !s.is_empty());
    while let Some(p) = parts.next() {
        if p.len() < 4 { continue }
        let (xy, path) = (&p[..2], &p[3..]);
        let x = xy.chars().next().unwrap_or(' '); let y = xy.chars().nth(1).unwrap_or(' ');
        if x == 'R' || x == 'C' { parts.next(); }
        let code = if xy == "??" { "?" } else if x == 'A' || y == 'A' { "A" } else if x == 'D' || y == 'D' { "D" } else if x == 'R' { "R" } else { "M" };
        out.push((root.join(path).to_string_lossy().to_string(), code.into()));
    }
    out
}

pub fn git(root: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new("git").arg("-C").arg(root).args(args).output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).to_string()) }
}
pub fn git_status(root: &str) -> Vec<(String, String)> {
    if super::remote::is_remote(root) { return vec![] }
    match git(root, &["status", "--porcelain=v1", "-z", "-uall"]) {
        Ok(raw) => { let top = git(root, &["rev-parse", "--show-toplevel"]).unwrap_or_default(); let base = if top.trim().is_empty() { PathBuf::from(root) } else { PathBuf::from(top.trim()) }; parse_porcelain(&base, &raw) }
        Err(_) => vec![],
    }
}
pub fn git_branch(root: &str) -> Option<String> { if super::remote::is_remote(root) { return None } git(root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }
pub fn git_show_head(root: &str, path: &str) -> String {
    let top = git(root, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
    let rel = Path::new(path).strip_prefix(top.trim()).map(|p| p.to_string_lossy().to_string()).unwrap_or(path.to_string());
    git(root, &["show", &format!("HEAD:{rel}")]).unwrap_or_default()
}

/// File kinds and their badges (src/lib/editor.ts kindOf + BADGES).
pub fn kind_of(path: &str) -> &'static str {
    let n = path.rsplit('/').next().unwrap_or("").to_lowercase();
    if n.ends_with(".blade.php") { return "blade" }
    if n == ".env" || n.starts_with(".env.") { return "env" }
    if n.ends_with(".lock") || n == "package-lock.json" { return "lock" }
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "php" => "php", "ts" => "ts", "tsx" => "tsx", "js" | "jsx" | "mjs" => "js", "py" => "py", "rs" => "rs", "json" => "json", "md" => "md",
        "yml" | "yaml" => "yml", "sql" => "sql", "toml" => "toml", "css" => "css", "html" => "html", "sh" | "zsh" => "sh", "xml" => "xml",
        "java" => "java", "kt" | "kts" => "kt", "properties" => "props", "vue" => "vue", _ => "file",
    }
}
pub fn badge(kind: &str) -> (&'static str, u32) {
    match kind {
        "php" => ("PHP", 0x8d97e0), "blade" => ("BLD", 0xf08aa0), "ts" => ("TS", 0x6fa8ff), "tsx" => ("TSX", 0x5fd3d0), "js" => ("JS", 0xf2c76d),
        "py" => ("PY", 0xf2c76d), "rs" => ("RS", 0xe08a63), "json" => ("{ }", 0xf2b66d), "md" => ("MD", 0x98a0b0), "env" => ("ENV", 0x8fd19e),
        "yml" => ("YML", 0xb794f6), "sql" => ("SQL", 0x5fd3d0), "toml" => ("TML", 0xe08a63), "css" => ("CSS", 0xb794f6), "html" => ("HTM", 0xf08aa0),
        "sh" => ("SH", 0x8fd19e), "lock" => ("LCK", 0x7f8796), "xml" => ("XML", 0xf2b66d), "java" => ("JVA", 0xe08a63), "kt" => ("KT", 0xb794f6),
        "props" => ("PRP", 0x8fd19e), "vue" => ("VUE", 0x5fcf9a), _ => ("TXT", 0x7f8796),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn porcelain_codes() {
        let v = parse_porcelain(Path::new("/r"), " M a.php\0?? b.txt\0A  c.rs\0R  new.rs\0old.rs\0");
        assert_eq!(v, vec![("/r/a.php".into(), "M".into()), ("/r/b.txt".into(), "?".into()), ("/r/c.rs".into(), "A".into()), ("/r/new.rs".into(), "R".into())]);
    }
}

/// The user's login shell (its PATH, version managers, aliases): $SHELL, else zsh on a Mac and bash elsewhere.
pub fn login_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty() && std::path::Path::new(s).exists())
        .unwrap_or_else(|| if cfg!(target_os = "macos") { "/bin/zsh".into() } else if std::path::Path::new("/bin/bash").exists() { "/bin/bash".into() } else { "/bin/sh".into() })
}
