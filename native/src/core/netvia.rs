//! (0.9.6) Network through a machine: a project on this computer keeps its work here (Claude Code and its tools, builds,
//! the editor), while its connections go out through a Tern machine the person picked, like a per-project VPN: Claude's
//! traffic with Anthropic, its databases, its web pages, and (only when asked) its commands. Each connection becomes a
//! stream over Tern's encrypted link (iroh, QUIC) and comes out on that machine (`remote::socks`). When the machine is
//! offline the project says so and waits: never a silent fall back to this computer's network.
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Mutex;

fn yes() -> bool { true }
/// A project's choice (saved with the project).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct NetVia {
    /// the machine's id (Settings → Remote) and its name as shown
    pub machine: String,
    #[serde(default)] pub name: String,
    /// Claude's traffic (Stream and CLI engines, automations of this project)
    #[serde(default = "yes")] pub claude: bool,
    /// (0.9.6 only; 0.9.9: each database connection chooses its own way) kept so older saved choices still read
    #[serde(default = "yes")] pub dbs: bool,
    /// the web panel's pages of this project
    #[serde(default = "yes")] pub web: bool,
    /// the project's terminals and Claude's Bash commands (off: they use this computer's network)
    #[serde(default)] pub commands: bool,
}

static MAP: Mutex<Option<HashMap<String, NetVia>>> = Mutex::new(None);
static LAST: Mutex<Option<HashMap<String, (u64, String)>>> = Mutex::new(None);
/// (0.9.9) A connection went through a machine (for "Last connection through it: 2 min ago (Claude)").
fn used(machine: &str, what: &str) { LAST.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(HashMap::new).insert(machine.to_string(), (crate::core::team::now(), what.to_string())); }
pub fn last_used(machine: &str) -> Option<(u64, String)> { LAST.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.get(machine).cloned() }

/// What the window knows (every project with a choice): set again whenever it changes.
pub fn set_all(v: impl IntoIterator<Item = (String, NetVia)>) {
    *MAP.lock().unwrap_or_else(|e| e.into_inner()) = Some(v.into_iter().filter(|(_, n)| !n.machine.is_empty()).map(|(r, n)| (r.trim_end_matches('/').to_string(), n)).collect());
}
/// The choice of the project that holds `dir` (its folder or one inside it; the longest match).
pub fn for_dir(dir: &str) -> Option<NetVia> {
    // (0.10.0) a worktree session (in ~/.tern/worktrees) has its project's network
    let find = |d: &str| { let g = MAP.lock().unwrap_or_else(|e| e.into_inner()); let d = d.trim_end_matches('/');
        g.as_ref()?.iter().filter(|(r, _)| d == r.as_str() || d.starts_with(&format!("{r}/"))).max_by_key(|(r, _)| r.len()).map(|(_, n)| n.clone()) };
    find(dir).or_else(|| crate::core::remote::wt::main_root(dir).and_then(|r| find(&r)))
}
fn shown(v: &NetVia) -> String { if v.name.is_empty() { crate::core::remote::short(&v.machine) } else { v.name.clone() } }
/// The machine's proxy on this computer (127.0.0.1:port), when the machine is online; else why not, in plain words.
pub fn proxy_port(v: &NetVia) -> Result<u16, String> {
    proxy_online(v)?;
    crate::core::remote::socks::port_for(&v.machine)
}
/// The wrapper Claude Code runs each Bash command (and local MCP server) through: Claude Code's own documented
/// CLAUDE_CODE_SHELL_PREFIX; it gets the whole command as one text for a shell. One wrapper for both of Tern's needs,
/// each turned on by its own variable (so both can be on and the order they are added in does not matter):
/// TERN_NET_DIRECT=1 the command uses this computer's network, not the machine's; TERN_HIDE_KEY=1 (0.10.0) the
/// command never sees the Claude key or token Tern gave Claude (instead of CLAUDE_CODE_SUBPROCESS_ENV_SCRUB, which
/// makes Claude Code force every session to the "default" permission mode). A prefix of the person's own is kept.
const WRAPPER: &str = "#!/bin/sh\n# Tern: what a command Claude runs gets (see the comments in Tern's netvia.rs)\nif [ \"$TERN_HIDE_KEY\" = 1 ]; then unset ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN CLAUDE_CODE_OAUTH_TOKEN; fi\nif [ \"$TERN_NET_DIRECT\" = 1 ]; then unset HTTPS_PROXY https_proxy HTTP_PROXY http_proxy ALL_PROXY all_proxy NO_PROXY no_proxy; fi\nunset TERN_HIDE_KEY TERN_NET_DIRECT\nif [ -n \"$TERN_PREV_PREFIX\" ]; then p=\"$TERN_PREV_PREFIX\"; unset TERN_PREV_PREFIX; exec \"$p\" \"$@\"; fi\nif [ \"$#\" -eq 1 ]; then exec \"${SHELL:-/bin/sh}\" -c \"$1\"; fi\nexec \"$@\"\n";
fn wrapper() -> Result<String, String> {
    let p = std::path::Path::new(&crate::backend::extras::home()).join(".tern").join("claude-shell.sh");
    if std::fs::read_to_string(&p).ok().as_deref() != Some(WRAPPER) {
        if let Some(d) = p.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
        // a file of its own, renamed into place: a Claude starting meanwhile never runs half a wrapper
        let tmp = p.with_extension(format!("sh.{}", std::process::id()));
        std::fs::write(&tmp, WRAPPER).map_err(|e| e.to_string())?;
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?; }
        std::fs::rename(&tmp, &p).map_err(|e| e.to_string())?;
        let _ = std::fs::remove_file(p.with_file_name("net-direct.sh")); // the network-only wrapper of 0.9.6–0.9.10
    }
    Ok(p.to_string_lossy().to_string())
}
/// The variables that run Claude's commands through Tern's wrapper with `flag` ("TERN_NET_DIRECT" or "TERN_HIDE_KEY")
/// on. Both may be added for one Claude: they set the same prefix.
pub fn shell_wrap(flag: &str) -> Result<Vec<(String, String)>, String> {
    let mut e = vec![("CLAUDE_CODE_SHELL_PREFIX".to_string(), wrapper()?), (flag.to_string(), "1".to_string())];
    if let Ok(prev) = std::env::var("CLAUDE_CODE_SHELL_PREFIX") { if !prev.is_empty() && !prev.ends_with("/.tern/claude-shell.sh") { e.push(("TERN_PREV_PREFIX".into(), prev)); } }
    Ok(e)
}
/// The proxy variables every program understands (curl, npm, git, pip, Node, Python…).
fn proxy_vars(port: u16) -> Vec<(String, String)> {
    let h = format!("http://127.0.0.1:{port}");
    vec![("HTTPS_PROXY".into(), h.clone()), ("https_proxy".into(), h.clone()), ("HTTP_PROXY".into(), h.clone()), ("http_proxy".into(), h),
         ("ALL_PROXY".into(), format!("socks5h://127.0.0.1:{port}")), ("all_proxy".into(), format!("socks5h://127.0.0.1:{port}")),
         ("NO_PROXY".into(), "localhost,127.0.0.1,::1".into()), ("no_proxy".into(), "localhost,127.0.0.1,::1".into())]
}
/// For a Claude started in `dir`: the variables that send its traffic through the machine (and keep its Bash on this
/// computer's network unless the project's commands go through too). None: this computer's network.
pub fn claude_env(dir: &str) -> Result<Option<Vec<(String, String)>>, String> {
    let Some(v) = for_dir(dir).filter(|v| v.claude) else { return Ok(None) };
    let port = proxy_port(&v)?; used(&v.machine, "Claude");
    let mut e = proxy_vars(port);
    if !v.commands { e.extend(shell_wrap("TERN_NET_DIRECT")?); }
    Ok(Some(e))
}
/// For the CLI engine's live-streaming proxy: the machine's proxy port it connects onward through. None: straight.
pub fn claude_upstream(dir: &str) -> Result<Option<u16>, String> {
    match for_dir(dir).filter(|v| v.claude) { Some(v) => proxy_port(&v).map(Some), None => Ok(None) }
}
/// For a terminal of the project: the proxy variables when its commands go through the machine.
pub fn command_env(dir: &str) -> Result<Vec<(String, String)>, String> {
    match for_dir(dir).filter(|v| v.commands) { Some(v) => { let p = proxy_port(&v)?; used(&v.machine, "a terminal"); Ok(proxy_vars(p)) } None => Ok(vec![]) }
}
/// For the web panel's pages of the project: the machine they load through.
pub fn web_machine(dir: &str) -> Option<String> { for_dir(dir).filter(|v| v.web).map(|v| v.machine) }

/// Whether any project has a choice (nothing to look up otherwise).
pub fn any() -> bool { MAP.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| !m.is_empty()) }

/// A local port whose every connection is a stream to `host:port` as the machine reaches it (a database, for any
/// engine: its driver just connects to 127.0.0.1). It stops when dropped.
pub struct Forward { pub port: u16, stop: tokio::sync::watch::Sender<bool> }
impl Drop for Forward { fn drop(&mut self) { let _ = self.stop.send(true); } }
pub async fn forward(v: &NetVia, host: &str, port: u16) -> Result<Forward, String> {
    proxy_online(v)?; used(&v.machine, "a database");
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.map_err(|e| e.to_string())?;
    let lp = l.local_addr().map_err(|e| e.to_string())?.port();
    let (tx, mut rx) = tokio::sync::watch::channel(false);
    let (h, m) = (host.to_string(), v.machine.clone());
    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = rx.changed() => break,
                a = l.accept() => {
                    let Ok((c, _)) = a else { continue };
                    let (h, m) = (h.clone(), m.clone());
                    tokio::spawn(async move {
                        let Ok(link) = crate::core::remote::link(&m) else { return };
                        let Ok((mut s, mut r)) = link.tunnel(&h, port).await else { return };
                        let (mut cr, mut cw) = c.into_split();
                        let up = async { let _ = tokio::io::copy(&mut cr, &mut s).await; let _ = s.finish(); };
                        let down = async { let _ = tokio::io::copy(&mut r, &mut cw).await; let _ = tokio::io::AsyncWriteExt::shutdown(&mut cw).await; };
                        tokio::join!(up, down);
                    });
                }
            }
        }
    });
    Ok(Forward { port: lp, stop: tx })
}
#[cfg(test)] thread_local! { static ENGINE_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
fn in_engine() -> bool {
    #[cfg(test)] if ENGINE_TEST.with(|c| c.get()) { return true }
    crate::core::remote::localengine::is_engine_process()
}
fn proxy_online(v: &NetVia) -> Result<(), String> {
    // (0.10.0) This Mac's engine (automations with the window closed) has no link to machines yet: it says so and does
    // not run, never on this computer's network instead, and never "offline" while the window shows the machine online
    if in_engine() { return Err(format!("Needs {}'s network: open Tern to run it", shown(v))) }
    let link = crate::core::remote::link(&v.machine).map_err(|e| format!("{} cannot be reached: {e}", shown(v)))?;
    if link.state().online() { Ok(()) } else { Err(format!("{} is offline: this project's network goes through it, so it waits until it is back (or choose This computer in the project's Network…)", shown(v))) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_projects_choice_is_found_from_any_folder_inside_it() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let v = NetVia { machine: "m1".into(), name: "Office".into(), claude: true, dbs: true, web: true, commands: false };
        set_all([("/w/shop/".to_string(), v.clone()), ("/w/shop/api".to_string(), NetVia { machine: "m2".into(), ..v.clone() })]);
        assert_eq!(for_dir("/w/shop").map(|x| x.machine), Some("m1".into()));
        assert_eq!(for_dir("/w/shop/src/a").map(|x| x.machine), Some("m1".into()));
        assert_eq!(for_dir("/w/shop/api/x").map(|x| x.machine), Some("m2".into()), "the project nearest the folder");
        assert!(for_dir("/w/shopping").is_none(), "a folder with a longer name is not inside");
        assert!(command_env("/w/shop").unwrap().is_empty(), "commands stay on this computer's network by default");
        set_all([]);
        assert!(for_dir("/w/shop").is_none() && claude_env("/w/shop").unwrap().is_none());
    }
    #[test]
    fn the_wrapper_keeps_a_command_on_this_computers_network() {
        let d = std::env::temp_dir().join(format!("tern-net-wrap-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let w = d.join("w.sh"); std::fs::write(&w, WRAPPER).unwrap();
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&w, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        // as Claude Code calls it: the whole command as one text, with the proxy set around it
        let run = |net: bool, hide: bool| { let mut c = std::process::Command::new(&w);
            c.arg("echo \"p=[$HTTPS_PROXY] k=[$ANTHROPIC_API_KEY][$CLAUDE_CODE_OAUTH_TOKEN] f=[$TERN_HIDE_KEY$TERN_NET_DIRECT]\" 'a b'")
             .env("HTTPS_PROXY", "http://127.0.0.1:9").env("ANTHROPIC_API_KEY", "sk-ant-x").env("CLAUDE_CODE_OAUTH_TOKEN", "sk-ant-oat-y").env("SHELL", "/bin/sh").env_remove("TERN_PREV_PREFIX");
            if net { c.env("TERN_NET_DIRECT", "1"); } else { c.env_remove("TERN_NET_DIRECT"); }
            if hide { c.env("TERN_HIDE_KEY", "1"); } else { c.env_remove("TERN_HIDE_KEY"); }
            String::from_utf8_lossy(&c.output().unwrap().stdout).trim().to_string() };
        // each switch does its own part only, and both together (a project with an account and its network through a machine)
        assert_eq!(run(true, false), "p=[] k=[sk-ant-x][sk-ant-oat-y] f=[] a b");
        assert_eq!(run(false, true), "p=[http://127.0.0.1:9] k=[][] f=[] a b", "(0.10.0) the key is hidden, the person's own proxy kept");
        assert_eq!(run(true, true), "p=[] k=[][] f=[] a b");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// (0.10.0) The account's and the network's variables set the same prefix: added in either order, both stay on.
    #[test]
    fn the_account_and_the_network_share_one_wrapper() {
        let (a, b) = (shell_wrap("TERN_HIDE_KEY").unwrap(), shell_wrap("TERN_NET_DIRECT").unwrap());
        let pre = |v: &Vec<(String, String)>| v.iter().find(|(k, _)| k == "CLAUDE_CODE_SHELL_PREFIX").map(|x| x.1.clone());
        assert_eq!(pre(&a), pre(&b));
        let mut both: std::collections::HashMap<String, String> = a.into_iter().collect(); both.extend(b);
        assert_eq!((both.get("TERN_HIDE_KEY").map(String::as_str), both.get("TERN_NET_DIRECT").map(String::as_str)), (Some("1"), Some("1")));
    }
    /// (0.10.0) This Mac's engine cannot reach machines: a project whose network goes through one is not run there,
    /// with the reason in plain words (it said "offline" while the window showed the machine online).
    #[test]
    fn the_engine_says_it_needs_the_machines_network() {
        let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let v = NetVia { machine: "m1".into(), name: "Office".into(), claude: true, ..Default::default() };
        set_all([("/w/eng".to_string(), v)]);
        ENGINE_TEST.with(|c| c.set(true));
        let e = claude_env("/w/eng").unwrap_err();
        ENGINE_TEST.with(|c| c.set(false));
        set_all([]);
        assert_eq!(e, "Needs Office's network: open Tern to run it");
    }
    static TEST_LOCK: Mutex<()> = Mutex::new(());
}
