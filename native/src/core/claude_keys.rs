//! This person's Claude API keys for servers (0.7.5): named keys kept in the Keychain, the one servers use by default
//! (or off: each server's own account), and a choice per server (as the default, off, or one of the keys). A server is
//! sent only the key chosen for it, with its name (the session list says "Mac's key (Work client)").

use super::store::{RemoteMac, Settings};

/// The Keychain item of one key (before 0.7.5 there was one: `OLD`).
pub fn item(name: &str) -> String { format!("tern-claude-key:{name}") }
pub const OLD: &str = "tern-my-claude-api-key";
/// The name the key of before 0.7.5 gets.
pub const OLD_NAME: &str = "My key";

/// (0.11.1) What the Keychain said, kept in memory (Settings draws its account rows on every frame: a Keychain read each
/// time made scrolling slow); forgotten on every change made here, and after 30 seconds (a change from elsewhere).
static CACHE: std::sync::Mutex<Option<std::collections::HashMap<String, (Option<String>, std::time::Instant)>>> = std::sync::Mutex::new(None);
fn forget_cached() { if let Some(m) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { m.clear(); } }
pub fn get(name: &str) -> Option<String> {
    let k = item(name);
    if let Some((v, t)) = CACHE.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|m| m.get(&k).cloned()) { if t.elapsed() < std::time::Duration::from_secs(30) { return v } }
    let v = super::db::keychain::get(&k).filter(|k| !k.trim().is_empty());
    CACHE.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(k, (v.clone(), std::time::Instant::now()));
    v
}
/// Add (or replace) a key; the first one becomes the default.
pub fn add(s: &mut Settings, name: &str, key: &str) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() { return Err("Give the key a name (for example Personal, or the client's name)".into()) }
    if name.chars().count() > 40 { return Err("A shorter name, please (40 letters at most)".into()) }
    // ("=" is Project Settings' Default in its list)
    if name == "off" || name == "=" { return Err("Choose another name".into()) }
    let key = key.trim();
    if !key.starts_with("sk-") { return Err("That does not look like a Claude API key (sk-ant-api…) or a token from `claude setup-token` (sk-ant-oat…)".into()) }
    forget_cached();
    super::db::keychain::set(&item(name), key)?;
    if !s.claude_keys.iter().any(|n| n == name) { s.claude_keys.push(name.to_string()); }
    if s.claude_keys.len() == 1 && s.claude_default.is_empty() { s.claude_default = name.to_string(); }
    Ok(())
}
/// Remove a key. (0.9.9) Never while something uses it (a server, a project, a default): what used it would quietly
/// run on another account (a company project on a personal one). `projects`: the projects that chose it.
pub fn remove(s: &mut Settings, name: &str, projects: &[String]) -> Result<(), String> {
    let mut users: Vec<String> = vec![];
    if s.claude_default == name { users.push("the default for servers".into()); }
    if s.claude_local == name { users.push("the default for projects on this device".into()); }
    for m in s.remote_macs.iter().filter(|m| m.claude == name) { users.push(m.name.clone()); }
    users.extend(projects.iter().map(|p| format!("the project {p}")));
    // (0.10.0) and what Tern's other windows use it for (their own state files): their projects, here or on another
    // machine, and their default
    for o in super::store::other_windows_quiet() {
        if o.settings.claude_local == name && s.claude_local != name { users.push("the default for projects in another window".into()); }
        for p in o.projects.iter().filter(|p| p.claude_key.as_deref() == Some(name)) { let u = format!("the project {} (another window)", p.name); if !users.contains(&u) { users.push(u); } }
    }
    if !users.is_empty() { return Err(format!("\"{name}\" is used by {}: choose another account for them first (Settings → Claude → Account)", users.join(", "))) }
    forget_cached();
    let _ = super::db::keychain::set(&item(name), "");
    s.claude_keys.retain(|n| n != name);
    Ok(())
}
/// (0.9.9) A subscription token from `claude setup-token` (billed to that claude.ai plan; it gets no claude.ai
/// connectors), not an API key.
pub fn is_token(key: &str) -> bool { key.trim().starts_with("sk-ant-oat") }
/// Claude's environment for a key or token: exactly that one credential (the other kinds taken away, so nothing in
/// this Mac's own environment wins over it), and never visible to the commands Claude runs: (0.10.0) Tern's shell
/// wrapper takes it away from them. Not CLAUDE_CODE_SUBPROCESS_ENV_SCRUB: with it Claude Code forces every session to
/// the "default" permission mode ("Permission mode forced to default"), so Auto-edit and the rest stopped working.
pub fn env_for(key: &str) -> (Vec<(String, String)>, Vec<&'static str>) {
    let k = key.trim().to_string();
    // the wrapper could not be written (a full disk): the key is still used; its commands see it, as with a plain CLI
    let mut set = crate::core::netvia::shell_wrap("TERN_HIDE_KEY").unwrap_or_else(|e| { eprintln!("tern: Claude's shell wrapper: {e}"); vec![] });
    if is_token(&k) { set.push(("CLAUDE_CODE_OAUTH_TOKEN".into(), k)); (set, vec!["ANTHROPIC_API_KEY", "ANTHROPIC_AUTH_TOKEN"]) }
    else { set.push(("ANTHROPIC_API_KEY".into(), k)); (set, vec!["ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN"]) }
}
/// The key of before 0.7.5 (one, used on every server) becomes "My key", the default: nothing changes for anyone.
pub fn move_old(s: &mut Settings) -> bool {
    if s.claude_keys_moved { return false }
    s.claude_keys_moved = true;
    if let Some(k) = super::db::keychain::get(OLD).filter(|k| !k.trim().is_empty()) {
        forget_cached();
        if super::db::keychain::set(&item(OLD_NAME), &k).is_ok() {
            if !s.claude_keys.iter().any(|n| n == OLD_NAME) { s.claude_keys.push(OLD_NAME.into()); }
            if s.claude_default.is_empty() { s.claude_default = OLD_NAME.into(); }
            let _ = super::db::keychain::set(OLD, "");
        }
    }
    true
}
/// (0.9.10) Keys now go to every machine, Macs too (before: Tern Servers only). Once: a Mac that followed "the
/// default" keeps its own sign-in, as before, so nothing changes by itself; the person chooses a key for it.
pub fn macs_keep_own(s: &mut Settings) -> bool {
    if s.macs_keep_own { return false }
    s.macs_keep_own = true;
    for m in s.remote_macs.iter_mut().filter(|m| !m.server && m.claude.is_empty()) { m.claude = "off".into(); }
    true
}
/// What a server's choice is, in words ("As the default (Personal)", "Off", "Work client").
pub fn choice(m: &RemoteMac) -> &'static str { match m.claude.as_str() { "" => "default", "off" => "off", _ => "key" } }
/// The key sessions on this server use: (its name, the key), or None for the server's own account. A key that is gone
/// counts as the default.
pub fn effective(s: &Settings, m: &RemoteMac) -> Option<(String, String)> {
    let name = match m.claude.as_str() {
        "off" => return None,
        "" => s.claude_default.clone(),
        n if s.claude_keys.iter().any(|k| k == n) => n.to_string(),
        _ => s.claude_default.clone(),
    };
    if name.is_empty() { return None }
    get(&name).map(|k| (name, k))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mac(id: &str, claude: &str) -> RemoteMac { RemoteMac { id: id.into(), name: format!("{id}-name"), server: true, claude: claude.into(), ..Default::default() } }
    /// Every combination the person asked for: the default on or off; each server as the default, off, or its own key.
    #[test]
    fn each_server_follows_the_default_or_its_own_choice() {
        let mut s = Settings::default();
        add(&mut s, "Personal T", "sk-ant-personal").unwrap();
        add(&mut s, "Work client T", "sk-ant-work").unwrap();
        assert_eq!(s.claude_default, "Personal T", "the first key is the default");
        let (a, b, c) = (mac("a", ""), mac("b", "off"), mac("c", "Work client T"));
        let k = |m: &RemoteMac, s: &Settings| effective(s, m).map(|x| x.0);
        assert_eq!((k(&a, &s), k(&b, &s), k(&c, &s)), (Some("Personal T".into()), None, Some("Work client T".into())));
        // the default off: A follows it; B stays off; C keeps its key; one turned on alone
        s.claude_default.clear();
        let d = mac("d", "Personal T");
        assert_eq!((k(&a, &s), k(&b, &s), k(&c, &s), k(&d, &s)), (None, None, Some("Work client T".into()), Some("Personal T".into())));
        // (0.9.9) a key in use is never removed: its server (or project, or a default) would quietly use another account
        s.claude_default = "Personal T".into();
        s.remote_macs = vec![c.clone()];
        let e = remove(&mut s, "Work client T", &[]).unwrap_err();
        assert!(e.contains("c-name"), "{e}");
        assert_eq!(k(&s.remote_macs[0].clone(), &s), Some("Work client T".into()), "still on its key");
        assert!(remove(&mut s, "Work client T", &["Shop".into()]).unwrap_err().contains("the project Shop"));
        s.remote_macs[0].claude = "off".into();
        remove(&mut s, "Work client T", &[]).unwrap();
        assert!(remove(&mut s, "Personal T", &[]).unwrap_err().contains("the default for servers"));
        s.claude_default.clear();
        remove(&mut s, "Personal T", &[]).unwrap();
        assert!(s.claude_keys.is_empty() && k(&a, &s).is_none());
        assert!(add(&mut s, "", "sk-x").is_err() && add(&mut s, "x", "nope").is_err() && add(&mut s, "off", "sk-x").is_err() && add(&mut s, "=", "sk-x").is_err());
    }
    /// (0.10.0) A key that another window's project uses (its own state-2.json), here or on another machine, is not
    /// removed from this window: that project would fail at its next start.
    #[test]
    fn a_key_another_window_uses_is_not_removed() {
        let _g = crate::core::store::STATE_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("tern-keys-win-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let st = |root: &str, key: &str| serde_json::json!({"projects": [{"id": "p", "name": "Shop", "root": root, "color": "#7aa2ff", "tabs": [], "sessions": [], "split": "1", "panes": [], "claudeKey": key}], "activeId": "p", "settings": {"theme": "light", "fontSize": 16, "claudeMode": "acceptEdits"}, "layout": {"tree": 264, "claude": 600, "term": 240, "claudeDock": "side", "claudeH": 320}, "showTree": true}).to_string();
        std::fs::write(d.join("state.json"), st("/w/one", "")).unwrap();
        std::fs::write(d.join("state-2.json"), st("m1:/w/shop", "Client W")).unwrap();
        let old = std::env::var("TERN_NATIVE_STATE").ok();
        unsafe { std::env::set_var("TERN_NATIVE_STATE", d.join("state.json")); }
        let mut s = Settings::default();
        let r = remove(&mut s, "Client W", &[]);
        let wins = crate::core::store::windows_quiet().len();
        unsafe { match old { Some(v) => std::env::set_var("TERN_NATIVE_STATE", v), None => std::env::remove_var("TERN_NATIVE_STATE") } }
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(wins, 2, "both windows' files are read");
        assert!(r.unwrap_err().contains("the project Shop (another window)"));
    }
    /// (0.9.10) Keys now go to every machine: once, a Mac that followed "the default" keeps its own sign-in (nothing
    /// changes by itself); a server and a Mac with its own choice keep theirs.
    #[test]
    fn other_macs_keep_their_own_sign_in_once_keys_go_everywhere() {
        let mut s = Settings::default();
        s.remote_macs = vec![RemoteMac { id: "mac".into(), ..Default::default() }, RemoteMac { id: "srv".into(), server: true, ..Default::default() }, RemoteMac { id: "mac2".into(), claude: "Work".into(), ..Default::default() }];
        assert!(macs_keep_own(&mut s) && !macs_keep_own(&mut s), "once");
        assert_eq!(s.remote_macs.iter().map(|m| m.claude.as_str()).collect::<Vec<_>>(), ["off", "", "Work"]);
    }
    /// The one key of before 0.7.5 becomes "My key", the default: every server goes on using it, as before.
    #[test]
    fn the_key_of_before_becomes_my_key_and_the_default() {
        let mut s = Settings::default();
        super::super::db::keychain::set(OLD, "sk-ant-old").unwrap();
        assert!(move_old(&mut s));
        assert!(!move_old(&mut s), "once");
        assert_eq!((s.claude_keys.clone(), s.claude_default.clone()), (vec![OLD_NAME.to_string()], OLD_NAME.to_string()));
        assert_eq!(effective(&s, &mac("a", "")).map(|x| x.1), Some("sk-ant-old".into()));
        assert!(super::super::db::keychain::get(OLD).is_none_or(|k| k.is_empty()));
        s.claude_default.clear(); let _ = remove(&mut s, OLD_NAME, &[]);
    }
}
