//! (0.9.9) Which Claude account a project on this computer uses: this Mac's own sign-in, or one of the person's saved
//! keys (an API key) or tokens (from `claude setup-token`). The window says which project uses what (each project's
//! choice, else the default for all projects); every Claude started for a project (Stream and CLI engines, its
//! automations) gets exactly that credential, never its terminals or the commands Claude runs. A project whose own
//! `.claude/settings*.json` sets an account itself keeps it: Claude Code's setting wins, and Tern says so.
use std::collections::HashMap;
use std::sync::Mutex;

static MAP: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Each project's account as the window knows it (root → "" for this Mac's sign-in, or a key's name).
pub fn set_all(v: impl IntoIterator<Item = (String, String)>) {
    *MAP.lock().unwrap_or_else(|e| e.into_inner()) = Some(v.into_iter().map(|(r, n)| (r.trim_end_matches('/').to_string(), n)).collect());
}
/// The account of the project that holds `dir` ("" or None: this Mac's own sign-in).
pub fn choice_for(dir: &str) -> Option<String> {
    let r = root_for(dir)?;
    let g = MAP.lock().unwrap_or_else(|e| e.into_inner());
    g.as_ref()?.get(&r).cloned().filter(|n| !n.is_empty())
}
/// The project `dir` is in (the longest root that holds it); (0.10.0) a worktree session's folder (in
/// ~/.tern/worktrees) is in its project.
fn root_for(dir: &str) -> Option<String> {
    let find = |d: &str| { let g = MAP.lock().unwrap_or_else(|e| e.into_inner()); let d = d.trim_end_matches('/');
        g.as_ref()?.keys().filter(|r| d == r.as_str() || d.starts_with(&format!("{r}/"))).max_by_key(|r| r.len()).cloned() };
    find(dir).or_else(|| crate::core::remote::wt::main_root(dir).and_then(|r| find(&r)))
}
/// (0.9.10) Projects on other machines that chose their own account: root ("id:/path") → "" for that machine's own
/// sign-in, or a key's or token's name. Not listed: the machine's choice for this device.
static REMOTE: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
pub fn set_remote(v: impl IntoIterator<Item = (String, String)>) {
    let new: HashMap<String, String> = v.into_iter().map(|(r, n)| (r.trim_end_matches('/').to_string(), n)).collect();
    let old = REMOTE.lock().unwrap_or_else(|e| e.into_inner()).replace(new.clone()).unwrap_or_default();
    // (0.10.0) the machines whose projects' choices changed get them at once (they keep them: the destination does the work)
    let mut machines: Vec<String> = old.keys().chain(new.keys()).filter(|r| old.get(*r) != new.get(*r)).filter_map(|r| crate::core::remote::split(r).map(|(id, _)| id.to_string())).collect();
    machines.sort(); machines.dedup();
    // (This Mac's engine reaches no machine: the window tells them)
    if machines.is_empty() || cfg!(test) || crate::core::remote::localengine::is_engine_process() { return }
    std::thread::spawn(move || { for id in machines {
        let Some(args) = remote_payload(&id) else { continue };
        if crate::core::remote::link(&id).is_ok_and(|l| l.state().online()) { let _ = crate::core::remote::call(&crate::core::remote::join(&id, "/"), "my_projects", args); }
    } });
}
/// (0.10.0) Whether the person keeps their key on each machine (Settings → Remote access): a project's key is kept
/// there only then.
static KEEP: Mutex<Option<HashMap<String, bool>>> = Mutex::new(None);
pub fn set_keep(v: impl IntoIterator<Item = (String, bool)>) { *KEEP.lock().unwrap_or_else(|e| e.into_inner()) = Some(v.into_iter().collect()); }
/// (0.10.0) What a machine is told of this device's projects there (`my_projects`): each one with its own account,
/// root → {key, label} or {own: true}. None: this Tern has no window's choices (nothing to say).
pub fn remote_payload(machine: &str) -> Option<serde_json::Value> {
    let g = REMOTE.lock().unwrap_or_else(|e| e.into_inner());
    let m = g.as_ref()?;
    let mut projects = serde_json::Map::new();
    for (r, name) in m.iter() {
        let Some((id, path)) = crate::core::remote::split(r) else { continue };
        if id != machine { continue }
        // a key that is gone is not sent (a start says so on this device, never another account)
        let v = if name.is_empty() { serde_json::json!({ "own": true }) } else { match crate::core::claude_keys::get(name) { Some(k) => serde_json::json!({ "key": k, "label": name }), None => continue } };
        projects.insert(path.trim_end_matches('/').to_string(), v);
    }
    let keep = KEEP.lock().unwrap_or_else(|e| e.into_inner()).as_ref().and_then(|k| k.get(machine).copied()).unwrap_or(false);
    Some(serde_json::json!({ "projects": projects, "keep": keep }))
}
/// For a session started on another machine in `dir`: (the key or token, its name, the machine's own sign-in), or None
/// for the machine's choice. A chosen key that is gone: why, never another account.
pub fn remote_start(dir: &str) -> Result<Option<(String, String, bool)>, String> {
    let g = REMOTE.lock().unwrap_or_else(|e| e.into_inner());
    let d = dir.trim_end_matches('/');
    let Some(name) = g.as_ref().and_then(|m| m.iter().filter(|(r, _)| d == r.as_str() || d.starts_with(&format!("{r}/"))).max_by_key(|(r, _)| r.len()).map(|(_, n)| n.clone())) else { return Ok(None) };
    if name.is_empty() { return Ok(Some((String::new(), String::new(), true))) }
    let key = crate::core::claude_keys::get(&name).ok_or_else(|| format!("This project's Claude account \"{name}\" is not saved here any more: choose another in Project Settings. It does not start on another account by itself."))?;
    Ok(Some((key, name, false)))
}
/// (0.9.10) Every project's network and Claude account from the saved state: what the window sets, and what This
/// Mac's engine reads by itself (its automations run with the window closed). `skip`: projects on this computer's network
/// for now (the window's "Use this computer's network for now").
pub fn sync_from(saved: &crate::core::store::Saved, skip: &std::collections::HashSet<String>) {
    sync_lists(&saved.settings, saved.projects.iter().map(|p| (p.root.clone(), p.net.clone(), p.claude_key.clone(), skip.contains(&p.id))), &[]);
}
/// The network and account lists from `settings` (the defaults) and projects (root, own network, own account, on this
/// computer's network for now);
/// `extra`: (0.10.0) more folders of this computer that follow the defaults (an automation's project whose tab is closed).
type ProjectChoice = (String, Option<crate::core::netvia::NetVia>, Option<String>, bool);
fn sync_lists(settings: &crate::core::store::Settings, projects: impl Iterator<Item = ProjectChoice>, extra: &[String]) {
    let def = settings.net_default.clone().filter(|d| !d.machine.is_empty());
    let projects: Vec<_> = projects.collect();
    let local = || projects.iter().filter(|p| !crate::core::remote::is_remote(&p.0)).map(|p| (p.0.clone(), p.1.clone(), p.2.clone(), p.3))
        .chain(extra.iter().filter(|r| !crate::core::remote::is_remote(r)).map(|r| (r.clone(), None, None, false)));
    crate::core::netvia::set_all(local().filter(|p| !p.3).filter_map(|(r, n, _, _)| match n { Some(n) if n.machine.is_empty() => None, Some(n) => Some(n), None => def.clone() }.map(|n| (r, n))));
    set_all(local().map(|(r, _, k, _)| (r, k.unwrap_or_else(|| settings.claude_local.clone()))));
    set_keep(settings.remote_macs.iter().map(|m| (m.id.clone(), m.keep_key)));
    set_remote(projects.iter().filter(|p| crate::core::remote::is_remote(&p.0)).filter_map(|p| p.2.clone().map(|k| (p.0.clone(), k))));
}
/// In This Mac's engine: read the windows' saved choices again when they changed (at most every 20 s). `roots`: the
/// folders whose automations run here.
pub fn engine_sync(roots: &[String]) {
    static SEEN: Mutex<Option<(Vec<std::time::SystemTime>, Vec<String>, std::time::Instant)>> = Mutex::new(None);
    // (0.10.0) every window's state (state.json, state-2.json…): a second window's projects have their account and network too
    let stamp: Vec<std::time::SystemTime> = { let first = crate::core::store::state_path();
        let mut v = vec![std::fs::metadata(&first).and_then(|m| m.modified()).ok()];
        if let Some(rd) = first.parent().and_then(|d| std::fs::read_dir(d).ok()) { let mut o: Vec<_> = rd.flatten().filter(|e| e.file_name().to_string_lossy().starts_with("state-")).filter_map(|e| e.metadata().and_then(|m| m.modified()).ok()).collect(); o.sort(); v.extend(o.into_iter().map(Some)); }
        v.into_iter().flatten().collect() };
    if stamp.is_empty() { return }
    let mut g = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_some_and(|(t, r, at)| (*t == stamp && r == roots) || at.elapsed().as_secs() < 20) { return }
    *g = Some((stamp, roots.to_vec(), std::time::Instant::now()));
    drop(g);
    // (0.10.0) read only: load() moves a state it cannot read aside (and starts an empty one), which the engine must
    // never do to the window's file (an older engine reading a newer state, a file being written right now)
    let wins = crate::core::store::windows_quiet();
    if wins.is_empty() { return }
    engine_lists(&wins.into_iter().map(|(_, s)| s).collect::<Vec<_>>(), roots);
}
/// (0.10.0) The lists from every window's state: window 1's defaults; each project's own choice (the first window that
/// has it); a folder whose automations run here but whose tab is closed follows the defaults (it had no account and
/// no network: this Mac's sign-in and network, while the default said otherwise).
fn engine_lists(wins: &[crate::core::store::Saved], roots: &[String]) {
    let mut seen = std::collections::HashSet::new();
    let projects: Vec<_> = wins.iter().flat_map(|w| w.projects.iter()).filter(|p| seen.insert(p.root.trim_end_matches('/').to_string())).map(|p| (p.root.clone(), p.net.clone(), p.claude_key.clone(), false)).collect();
    let extra: Vec<String> = roots.iter().filter(|r| !seen.contains(r.trim_end_matches('/'))).cloned().collect();
    sync_lists(&wins[0].settings, projects.into_iter(), &extra);
}
/// What the project's own Claude Code settings choose for its account, in words (None: nothing).
pub fn project_sets_own(root: &str) -> Option<String> {
    // (tests: their own folder, never the developer's own Claude Code settings)
    let user = if cfg!(test) { std::env::temp_dir().join(format!("tern-test-claude-config-{}", std::process::id())) } else {
        std::env::var("CLAUDE_CONFIG_DIR").ok().filter(|d| !d.is_empty()).map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::Path::new(&crate::backend::extras::home()).join(".claude")) };
    // the project's files, then (0.10.0) your own Claude Code settings: their `env` is applied over the one Tern sets
    let files = [(std::path::Path::new(root).join(".claude/settings.json"), ".claude/settings.json".to_string()), (std::path::Path::new(root).join(".claude/settings.local.json"), ".claude/settings.local.json".to_string()),
        (user.join("settings.json"), "your ~/.claude/settings.json".to_string())];
    // (0.11.3) kept while the three files stay the same: the Claude panel asks on every frame
    static KEPT: crate::core::memo::Memo<Option<String>> = crate::core::memo::Memo::new();
    let st = crate::core::memo::stamp(&files.iter().map(|f| f.0.clone()).collect::<Vec<_>>());
    KEPT.get(root, crate::core::memo::FILES_TTL, &st, || sets_own_in(files))
}
fn sets_own_in(files: [(std::path::PathBuf, String); 3]) -> Option<String> {
    for (f, said) in files {
        let Ok(t) = std::fs::read_to_string(&f) else { continue };
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else { continue };
        if v["apiKeyHelper"].is_string() { return Some(format!("{said} sets apiKeyHelper")) }
        for k in ["ANTHROPIC_API_KEY", "CLAUDE_CODE_OAUTH_TOKEN", "ANTHROPIC_AUTH_TOKEN", "CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_USE_VERTEX"] { if v["env"][k].is_string() { return Some(format!("{said} sets {k}")) } }
    }
    None
}
/// For a Claude started in `dir`: the variables to set and those to take away. Empty: this Mac's own sign-in (or the
/// project's own settings decide). A chosen key that is not on this Mac: why, in plain words (never another account).
pub fn session_env(dir: &str) -> Result<(Vec<(String, String)>, Vec<&'static str>), String> {
    let Some(name) = choice_for(dir) else { return Ok((vec![], vec![])) };
    if root_for(dir).and_then(|r| project_sets_own(&r)).is_some() { return Ok((vec![], vec![])) }
    let key = crate::core::claude_keys::get(&name).ok_or_else(|| format!("This project's Claude account \"{name}\" is not saved here any more: choose another in Project Settings. It does not start on another account by itself."))?;
    Ok(crate::core::claude_keys::env_for(&key))
}

#[cfg(test)]
pub(crate) mod tests {
    /// the project → account map is one for the whole program: tests that set it take turns
    pub(crate) static MAP_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());
    #[test]
    fn a_projects_account_is_found_and_its_own_settings_win() {
        let _g = MAP_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("tern-acct-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("own/.claude")).unwrap(); std::fs::create_dir_all(d.join("plain")).unwrap();
        std::fs::write(d.join("own/.claude/settings.json"), r#"{"env": {"ANTHROPIC_API_KEY": "sk-ant-api-own"}}"#).unwrap();
        let r = |x: &str| d.join(x).to_string_lossy().to_string();
        super::set_all([(r("own"), "Work".to_string()), (r("plain"), "Gone".to_string()), (r("mac"), String::new())]);
        assert_eq!(super::choice_for(&format!("{}/src", r("plain"))).as_deref(), Some("Gone"));
        assert!(super::choice_for(&r("mac")).is_none(), "this Mac's own sign-in: nothing to set");
        assert!(super::project_sets_own(&r("own")).is_some_and(|w| w.contains("ANTHROPIC_API_KEY")));
        assert_eq!(super::session_env(&r("own")).unwrap().0.len(), 0, "the project's own settings win");
        let e = super::session_env(&r("plain")).unwrap_err();
        assert!(e.contains("Gone") && e.contains("does not start on another account"), "{e}");
        // (0.10.0) your own Claude Code settings set an account too: their env wins over Tern's, so Tern says so
        let u = std::env::temp_dir().join(format!("tern-test-claude-config-{}", std::process::id())); std::fs::create_dir_all(&u).unwrap();
        std::fs::write(u.join("settings.json"), r#"{"apiKeyHelper": "/usr/local/bin/get-key"}"#).unwrap();
        assert!(super::project_sets_own(&r("plain")).is_some_and(|w| w.contains("~/.claude/settings.json") && w.contains("apiKeyHelper")));
        assert_eq!(super::session_env(&r("plain")).unwrap().0.len(), 0, "Tern sets none: Claude Code's settings decide");
        let _ = std::fs::remove_dir_all(&u);
        super::set_all([]);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.10.0) A worktree session runs in ~/.tern/worktrees, outside its project: it still has its project's account
    /// and network (they were lost: this Mac's sign-in and network, while the chip said the project's).
    #[test]
    fn a_worktree_session_has_its_projects_account_and_network() {
        let _g = MAP_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("tern-acct-wt-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let proj = d.join("shop"); let wt = d.join("worktrees/shop-w1");
        std::fs::create_dir_all(proj.join(".git/worktrees/w1")).unwrap(); std::fs::create_dir_all(wt.join("src")).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}/.git/worktrees/w1\n", proj.display())).unwrap();
        let root = proj.to_string_lossy().to_string();
        assert_eq!(crate::core::remote::wt::main_root(&wt.join("src").to_string_lossy()).as_deref(), Some(root.as_str()));
        assert!(crate::core::remote::wt::main_root(&root).is_none(), "the project itself is no worktree");
        super::set_all([(root.clone(), "Work".to_string())]);
        assert_eq!(super::choice_for(&wt.to_string_lossy()).as_deref(), Some("Work"));
        super::set_all([]);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.10.0) This Mac's engine reads every window's state: a second window's project has its own account, a project
    /// open in both keeps window 1's choice, and an automation's folder whose tab is closed follows the defaults (it got
    /// this Mac's sign-in and network).
    #[test]
    fn the_engine_reads_every_windows_projects_and_closed_ones_follow_the_defaults() {
        let _g = MAP_TEST.lock().unwrap_or_else(|e| e.into_inner());
        let _n = crate::core::netvia::tests::TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let proj = |id: &str, root: &str, key: Option<&str>| serde_json::from_value::<crate::core::store::Project>(serde_json::json!({"id": id, "name": id, "root": root, "color": "#7aa2ff", "tabs": [], "sessions": [], "split": "1", "panes": [], "claudeKey": key})).unwrap();
        let mut w1 = crate::core::store::Saved::default();
        w1.settings.claude_local = "Work".into();
        w1.settings.net_default = Some(crate::core::netvia::NetVia { machine: "m-office".into(), claude: true, ..Default::default() });
        w1.projects = vec![proj("a", "/w/eng-a", Some("Client"))];
        let mut w2 = crate::core::store::Saved::default();
        w2.projects = vec![proj("b", "/w/eng-b", Some("Other")), proj("a2", "/w/eng-a", Some("Not this"))];
        super::engine_lists(&[w1, w2], &["/w/eng-closed".to_string(), "/w/eng-b".to_string()]);
        assert_eq!(super::choice_for("/w/eng-b/src").as_deref(), Some("Other"), "window 2's project");
        assert_eq!(super::choice_for("/w/eng-a").as_deref(), Some("Client"), "window 1's choice for a project open in both");
        assert_eq!(super::choice_for("/w/eng-closed").as_deref(), Some("Work"), "a closed tab's automation: the default account");
        assert_eq!(crate::core::netvia::for_dir("/w/eng-closed").map(|v| v.machine).as_deref(), Some("m-office"), "and the default network");
        super::set_all([]); crate::core::netvia::set_all([]);
    }
    #[test]
    fn a_key_and_a_token_each_get_only_their_own_variable() {
        let (set, gone) = crate::core::claude_keys::env_for("sk-ant-oat01-abc");
        assert!(set.contains(&("CLAUDE_CODE_OAUTH_TOKEN".into(), "sk-ant-oat01-abc".into())) && gone.contains(&"ANTHROPIC_API_KEY"));
        let (set, gone) = crate::core::claude_keys::env_for(" sk-ant-api03-xyz ");
        assert!(set.contains(&("ANTHROPIC_API_KEY".into(), "sk-ant-api03-xyz".into())) && gone.contains(&"CLAUDE_CODE_OAUTH_TOKEN"));
        assert!(set.contains(&("TERN_HIDE_KEY".into(), "1".into())) && set.iter().any(|(k, _)| k == "CLAUDE_CODE_SHELL_PREFIX"), "the commands Claude runs never see it");
        // (0.10.0) never the scrub switch: with it Claude Code forces every session to the "default" permission mode
        assert!(!set.iter().any(|(k, _)| k == "CLAUDE_CODE_SUBPROCESS_ENV_SCRUB"), "{set:?}");
    }
    /// (0.10.0) With a project's key or token, the real Claude Code keeps the session's permission mode (the scrub
    /// switch Tern used before made it say "Permission mode forced to default"). A made-up key: Claude Code says its
    /// mode before it reaches Anthropic, so this costs nothing. `TERN_LIVE=1 cargo test a_keyed_session_keeps -- --ignored`
    #[test]
    #[ignore]
    fn a_keyed_session_keeps_its_permission_mode() {
        if std::env::var("TERN_LIVE").is_err() { return }
        use std::io::Write;
        let d = std::env::temp_dir().join(format!("tern-acct-mode-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let (set, gone) = crate::core::claude_keys::env_for("sk-ant-api03-made-up-for-a-test");
        let mut c = std::process::Command::new(crate::backend::claude_bin());
        for g in gone { c.env_remove(g); }
        let mut ch = c.envs(set).current_dir(&d).args(["-p", "--input-format", "stream-json", "--output-format", "stream-json", "--verbose", "--permission-mode", "acceptEdits", "--max-turns", "1"])
            .stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn().expect("claude starts");
        writeln!(ch.stdin.take().unwrap(), "{}", serde_json::json!({"type": "user", "message": {"role": "user", "content": "hi"}})).unwrap();
        let o = ch.wait_with_output().unwrap();
        let all = format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr));
        let _ = std::fs::remove_dir_all(&d);
        assert!(all.contains("\"permissionMode\":\"acceptEdits\"") && !all.contains("forced to default"), "{all}");
    }
}
