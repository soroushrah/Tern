//! Bring over what today's Tern (the web build) saved: projects with their open files, Claude sessions with their
//! conversations, settings and layout. Read from WebKit's local storage (a copy; the original is never touched).
use super::store::{Layout, Project, Saved, Session, Settings, Tab};
use serde_json::{json, Value};
use std::path::PathBuf;

fn storage_files() -> Vec<PathBuf> {
    let base = PathBuf::from(std::env::var("HOME").unwrap_or_default()).join("Library/WebKit/dev.tern.ide/WebsiteData");
    let mut out = vec![];
    let mut walk = vec![base];
    while let Some(d) = walk.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else { continue };
        for e in rd.flatten() { let p = e.path(); if p.is_dir() { walk.push(p) } else if p.file_name().is_some_and(|n| n == "localstorage.sqlite3") { out.push(p) } }
    }
    out.sort_by_key(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok()); out.reverse();
    out
}

/// The web build's localStorage items (key → JSON text).
/// The web build's saved items: the newest storage that has Tern's projects (pages opened in the web panel keep their
/// own storage in the same folder).
pub fn read_web_storage() -> Option<std::collections::HashMap<String, String>> {
    storage_files().into_iter().filter_map(|f| read_storage(&f)).find(|m| m.contains_key("tern.projects.v2"))
}
fn read_storage(src: &std::path::Path) -> Option<std::collections::HashMap<String, String>> {
    // a copy of its own: two reads at once (two tests, or two windows) must not share or delete each other's copy
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = std::env::temp_dir().join(format!("tern-import-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
    let _ = std::fs::create_dir_all(&tmp);
    for ext in ["", "-wal", "-shm"] { let f = std::path::PathBuf::from(format!("{}{ext}", src.display())); if f.exists() { let _ = std::fs::copy(&f, tmp.join(format!("localstorage.sqlite3{ext}"))); } }
    let o = std::process::Command::new("/usr/bin/sqlite3").arg(tmp.join("localstorage.sqlite3")).arg("select key || char(9) || hex(value) from ItemTable").output().ok()?;
    let _ = std::fs::remove_dir_all(&tmp);
    let mut m = std::collections::HashMap::new();
    for l in String::from_utf8_lossy(&o.stdout).lines() {
        let Some((k, h)) = l.split_once('\t') else { continue };
        let bytes: Vec<u8> = (0..h.len() / 2).filter_map(|i| u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()).collect();
        let u16s: Vec<u16> = bytes.chunks(2).map(|c| u16::from_le_bytes([c[0], *c.get(1).unwrap_or(&0)])).collect();
        m.insert(k.to_string(), String::from_utf16_lossy(&u16s));
    }
    Some(m)
}

fn session_from(v: &Value) -> Option<Session> {
    let mut v = v.clone(); let o = v.as_object_mut()?;
    let msgs: Vec<Value> = o.get("msgs").and_then(|m| m.as_array()).cloned().unwrap_or_default();
    // each message on its own, so one unknown shape never drops a conversation
    let good: Vec<Value> = msgs.into_iter().filter(|m| serde_json::from_value::<crate::core::claude::Msg>(m.clone()).is_ok_and(|m| !matches!(m, crate::core::claude::Msg::Newer(_)))).collect();
    o.insert("msgs".into(), Value::Array(good));
    for (k, d) in [("usage", json!({"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"thinking":0})), ("cost", json!(0.0)), ("turns", json!(0)), ("mode", json!("acceptEdits")), ("title", json!("Session"))] { o.entry(k).or_insert(d); }
    if o.get("status").and_then(|s| s.as_str()).is_some_and(|s| s == "working" || s == "waiting") { o.insert("status".into(), json!("idle")); }
    if !o.get("status").and_then(|s| s.as_str()).is_some_and(|s| ["idle", "done", "error", "working", "waiting"].contains(&s)) { o.insert("status".into(), json!("idle")); }
    for k in ["info", "ctxParts", "queue", "suggestion", "thinkingTokens", "compacting", "pendingMode", "cliTerm", "cliWhy", "cliWait"] { o.remove(k); }
    serde_json::from_value(v).ok()
}

/// Today's Tern state as the native app's, or None when there is nothing to import.
pub fn from_web() -> Option<Saved> {
    let m = read_web_storage()?;
    let pj: Value = serde_json::from_str(m.get("tern.projects.v2")?).ok()?;
    let mut projects = vec![];
    for p in pj["projects"].as_array().cloned().unwrap_or_default() {
        let r = &p["restoreTabs"];
        let tabs: Vec<Tab> = r["tabs"].as_array().map(|a| a.iter().filter_map(|t| t.as_str()).map(|t| Tab { path: t.into(), dirty: false }).collect()).unwrap_or_default();
        let expanded = r["expanded"].as_array().map(|a| a.iter().filter_map(|t| t.as_str()).map(|t| (t.to_string(), true)).collect()).unwrap_or_default();
        let sessions: Vec<Session> = p["sessions"].as_array().map(|a| a.iter().filter_map(session_from).collect()).unwrap_or_default();
        let s = |k: &str| p[k].as_str().map(String::from);
        projects.push(Project { own_copy: None, id: s("id").unwrap_or_else(super::store::uid), name: s("name").unwrap_or_default(), root: s("root").unwrap_or_default(), color: s("color").unwrap_or("#7aa2ff".into()),
            tabs, active: r["active"].as_str().map(String::from), expanded, sessions, active_session: s("activeSession"), terms: vec![], active_term: None,
            split: s("split").unwrap_or("1".into()), panes: p["panes"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default(),
            last_active: 0, recent: vec![], git: Default::default(), branch: None, touched: vec![], sel_dir: None, deps_dismissed: String::new(), editor_split: None, bookmarks: vec![], go_tags: None, java_home: None, android_home: None, web_build: None, team: vec![], inbox: vec![], checks: vec![], checks_fix: 0, checks_limit: 0, ci_fix: 0, net: None, claude_key: None, gitignore_asked: vec![] });
    }
    let mut settings = Settings::default();
    if let Some(Ok(sv)) = m.get("tern.settings.v1").map(|t| serde_json::from_str::<Value>(t)) {
        let mut base = serde_json::to_value(&settings).unwrap_or_default();
        if let (Some(b), Some(o)) = (base.as_object_mut(), sv.as_object()) { for (k, v) in o { if b.contains_key(k) || k == "claudeEngine" || k == "cliLive" { b.insert(k.clone(), v.clone()); } } }
        if let Ok(s) = serde_json::from_value(base) { settings = s; }
    }
    let mut layout = Layout::default(); let mut show_tree = true; let mut show_claude = true;
    if let Some(Ok(l)) = m.get("tern.layout.v1").map(|t| serde_json::from_str::<Value>(t)) {
        let f = |k: &str, d: f32| l[k].as_f64().map(|x| x as f32).unwrap_or(d);
        layout = Layout { tree: f("tree", 264.), claude: f("claude", 392.), term: f("term", 240.), claude_dock: l["claudeDock"].as_str().unwrap_or("side").into(), claude_h: f("claudeH", 320.), claude_max: l["claudeMax"].as_bool().unwrap_or(false), claude_open: l["claudeOpen"].as_bool().unwrap_or(false), ..Default::default() };
        show_tree = l["treeOpen"].as_bool().unwrap_or(true); show_claude = l["claudeOpen"].as_bool().unwrap_or(true);
    }
    let _ = show_claude;
    Some(Saved { recent: vec![], terms: vec![], main_window: None, windows: vec![], closed: vec![], unsent: vec![], texts: Default::default(), projects, active_id: pj["activeId"].as_str().map(String::from), settings, layout, show_tree, ideas: vec![] })
}

#[cfg(test)]
mod tests {
    #[test]
    fn imports_the_web_builds_projects_and_sessions() {
        let Some(m) = super::read_web_storage() else { eprintln!("no web Tern data here"); return };
        let raw: serde_json::Value = serde_json::from_str(&m["tern.projects.v2"]).unwrap();
        let s = super::from_web().expect("import");
        let want: Vec<(String, usize, usize)> = raw["projects"].as_array().unwrap().iter().map(|p| (p["name"].as_str().unwrap().to_string(), p["sessions"].as_array().unwrap().len(), p["sessions"].as_array().unwrap().iter().map(|x| x["msgs"].as_array().unwrap().len()).sum())).collect();
        let got: Vec<(String, usize, usize)> = s.projects.iter().map(|p| (p.name.clone(), p.sessions.len(), p.sessions.iter().map(|x| x.convo.msgs.len()).sum())).collect();
        eprintln!("web: {want:?}\nnative: {got:?}\nsettings fontSize {} chatSize {}", s.settings.font_size, s.settings.chat_size);
        assert_eq!(want, got, "every session and every message comes over");
    }
}
