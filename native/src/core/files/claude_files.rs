//! Claude Code's files: / commands, past sessions, transcripts. (0.11.4) Moved here from the earlier web-view app (src-tauri), where Tern's first backend lived.
use serde::{Serialize, Deserialize};
use crate::backend::extras::{home, claude_home};
// ---------- Claude Code: slash commands, past sessions, transcripts ----------
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Slash { pub name: String, pub desc: String, pub source: String }
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Hist { pub id: String, pub title: String, pub mtime: u64, pub turns: u32, pub branch: String }

fn frontmatter_desc(text: &str) -> String {
    let mut lines = text.lines();
    if lines.next().map(str::trim) != Some("---") { return String::new(); }
    for l in lines {
        if l.trim() == "---" { break; }
        if let Some(v) = l.strip_prefix("description:") { return v.trim().trim_matches(|c| c == '"' || c == '\'' || c == '>' || c == '|').trim().chars().take(140).collect(); }
    }
    String::new()
}
fn scan_md(dir: &std::path::Path, base: &std::path::Path, prefix: &str, source: &str, out: &mut Vec<Slash>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() { scan_md(&p, base, prefix, source, out); continue; }
        if p.extension().and_then(|x| x.to_str()) != Some("md") { continue; }
        let rel = p.strip_prefix(base).unwrap_or(&p).with_extension("");
        let name = rel.to_string_lossy().replace('/', ":");
        let desc = std::fs::read_to_string(&p).map(|t| frontmatter_desc(&t)).unwrap_or_default();
        out.push(Slash { name: format!("{prefix}{name}"), desc, source: source.into() });
    }
}
fn scan_skills(dir: &std::path::Path, prefix: &str, source: &str, out: &mut Vec<Slash>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let f = e.path().join("SKILL.md");
        if let Ok(t) = std::fs::read_to_string(&f) {
            let n = e.file_name().to_string_lossy().to_string();
            out.push(Slash { name: format!("{prefix}{n}"), desc: frontmatter_desc(&t), source: source.into() });
        }
    }
}
pub fn slash_commands_impl(root: &str, home: &str) -> Vec<Slash> {
    let mut out = Vec::new();
    let (h, r) = (std::path::Path::new(home), std::path::Path::new(root));
    scan_md(&h.join(".claude/commands"), &h.join(".claude/commands"), "", "user", &mut out);
    scan_md(&r.join(".claude/commands"), &r.join(".claude/commands"), "", "project", &mut out);
    scan_skills(&h.join(".claude/skills"), "", "skill", &mut out);
    scan_skills(&r.join(".claude/skills"), "", "skill", &mut out);
    if let Ok(t) = std::fs::read_to_string(h.join(".claude/plugins/installed_plugins.json")) {
        if let Ok(j) = serde_json::from_str::<serde_json::Value>(&t) {
            if let Some(map) = j.get("plugins").and_then(|p| p.as_object()) {
                for (key, entries) in map {
                    let plugin = key.split('@').next().unwrap_or(key);
                    for en in entries.as_array().into_iter().flatten() {
                        if let Some(pp) = en.get("projectPath").and_then(|v| v.as_str()) { if pp != root { continue; } }
                        let Some(ip) = en.get("installPath").and_then(|v| v.as_str()) else { continue };
                        let ip = std::path::Path::new(ip);
                        scan_md(&ip.join("commands"), &ip.join("commands"), &format!("{plugin}:"), plugin, &mut out);
                        scan_skills(&ip.join("skills"), &format!("{plugin}:"), plugin, &mut out);
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out.dedup_by(|a, b| a.name == b.name);
    out
}
/// Run one shell command in a folder (the chat's `!` mode). Output is capped; it is killed after 60 s.

/// An image file as a data: URL, for showing it in the chat (8 MB cap).

/// Rewind a conversation: copy its transcript up to (not including) the `keep`-th user prompt into a new session, so Claude resumes from there.
pub fn rewind_impl(root: &str, home: &str, id: &str, keep: usize) -> Result<String, String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return Err("bad id".into()); }
    let dir = project_dir(root, home);
    let t = std::fs::read_to_string(dir.join(format!("{id}.jsonl"))).map_err(|e| e.to_string())?;
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(1) ^ ((std::process::id() as u128) << 64);
    let new = format!("{:08x}-{:04x}-4{:03x}-a{:03x}-{:012x}", (n >> 8) as u32, (n >> 40) as u16, (n >> 56) as u16 & 0xfff, (n >> 72) as u16 & 0xfff, (n >> 24) as u64 & 0xffffffffffff);
    let mut prompts = 0usize; let mut out = String::new();
    for l in t.lines() {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(l) {
            if v["type"] == "user" && v["isSidechain"] != true && v["isMeta"] != true {
                let c = &v["message"]["content"];
                let is_prompt = c.is_string() || c.as_array().map(|a| a.iter().any(|b| b["type"] == "text" || b["type"] == "image")).unwrap_or(false);
                if is_prompt { if prompts == keep { break; } prompts += 1; }
            }
        }
        out.push_str(&l.replace(id, &new)); out.push('\n');
    }
    std::fs::write(dir.join(format!("{new}.jsonl")), out).map_err(|e| e.to_string())?;
    Ok(new)
}
pub fn claude_rewind(root: String, id: String, keep: usize) -> Result<String, String> { rewind_impl(&root, &claude_home(), &id, keep) }

pub fn home_dir() -> String { home() }

pub fn claude_slash(root: String) -> Vec<Slash> { slash_commands_impl(&root, &claude_home()) }

/// Claude Code stores a project's transcripts in ~/.claude/projects/<cwd with every non-alphanumeric char as '-'>/.
/// The process's cwd is the *physical* path (/tmp is /private/tmp) without a trailing slash, so look there first,
/// then under the path as written (a folder handed over by Finder / `tern` may carry a trailing slash).
pub fn project_dir(root: &str, home: &str) -> std::path::PathBuf {
    let enc = |p: &str| -> String { p.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect() };
    let base = std::path::Path::new(home).join(".claude/projects");
    let trimmed = if root.len() > 1 { root.trim_end_matches('/') } else { root };
    let real = std::fs::canonicalize(trimmed).map(|p| p.to_string_lossy().to_string()).unwrap_or_else(|_| trimmed.to_string());
    for c in [real.as_str(), trimmed, root] {
        let d = base.join(enc(c));
        if d.is_dir() { return d; }
    }
    base.join(enc(&real))
}
fn first_prompt(path: &std::path::Path) -> String {
    use std::io::BufRead;
    let Ok(f) = std::fs::File::open(path) else { return String::new() };
    for line in std::io::BufReader::new(f).lines().map_while(Result::ok) {
        if !line.contains("\"type\":\"user\"") { continue; }
        let Ok(j) = serde_json::from_str::<serde_json::Value>(&line) else { continue };
        if j.get("isMeta").and_then(|v| v.as_bool()) == Some(true) || j.get("isSidechain").and_then(|v| v.as_bool()) == Some(true) { continue; }
        let c = &j["message"]["content"];
        let t = match c { serde_json::Value::String(s) => s.clone(), serde_json::Value::Array(a) => a.iter().filter_map(|b| (b["type"] == "text").then(|| b["text"].as_str().unwrap_or("").to_string())).collect::<Vec<_>>().join(" "), _ => String::new() };
        let t = t.trim();
        if t.is_empty() || t.starts_with('<') { continue; }
        return crate::core::mention::words(t).trim().replace('\n', " ").chars().take(90).collect();
    }
    String::new()
}
pub fn history_impl(root: &str, home: &str) -> Vec<Hist> {
    let mut v: Vec<Hist> = Vec::new();
    let Ok(rd) = std::fs::read_dir(project_dir(root, home)) else { return v };
    for e in rd.flatten() {
        let p = e.path();
        if p.extension().and_then(|x| x.to_str()) != Some("jsonl") { continue; }
        let id = p.file_stem().unwrap().to_string_lossy().to_string();
        let mtime = e.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0);
        let title = first_prompt(&p);
        if title.is_empty() { continue; } // never had a real prompt
        let text = std::fs::read_to_string(&p).unwrap_or_default();
        // user lines that are real prompts (not tool results / meta), and the branch the session ran on
        let turns = text.lines().filter(|l| l.contains("\"type\":\"user\"") && !l.contains("tool_result") && !l.contains("\"isMeta\":true") && !l.contains("\"isSidechain\":true")).count() as u32;
        let branch = text.lines().find(|l| l.contains("\"gitBranch\"")).and_then(|l| serde_json::from_str::<serde_json::Value>(l).ok()).and_then(|j| j["gitBranch"].as_str().map(String::from)).filter(|b| b != "HEAD").unwrap_or_default();
        v.push(Hist { id, title, mtime, turns, branch });
    }
    v.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    v.truncate(60);
    v
}
pub fn claude_history(root: String) -> Vec<Hist> { history_impl(&root, &claude_home()) }
pub fn claude_transcript(root: String, id: String) -> Vec<String> {
    if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') { return vec![]; }
    let path = project_dir(&root, &claude_home()).join(format!("{id}.jsonl"));
    let Ok(t) = std::fs::read_to_string(path) else { return vec![] };
    let mut v: Vec<String> = t.lines().filter(|l| l.contains("\"type\":\"user\"") || l.contains("\"type\":\"assistant\"")).map(String::from).collect();
    if v.len() > 800 { v.drain(..v.len() - 800); }
    v
}


#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_history_names_a_chat_by_its_words_not_by_its_files() {
        let d = std::env::temp_dir().join(format!("tern-hist-{}-{}", std::process::id(), crate::core::store::uid())); std::fs::create_dir_all(&d).unwrap();
        let title = |text: &str| { let f = d.join("a.jsonl"); std::fs::write(&f, serde_json::json!({ "type": "user", "message": { "content": text } }).to_string() + "\n").unwrap(); first_prompt(&f) };
        assert_eq!(title("@\"/Users/x/my files/a.csv\" @\"/b.pdf\" sum these\nplease"), "sum these please");
        assert_eq!(title("@\"/Users/x/my files/a.csv\" @\"/b.pdf\""), "a.csv, b.pdf"); assert_eq!(title("only words"), "only words");
        let _ = std::fs::remove_dir_all(d);
    }
}
