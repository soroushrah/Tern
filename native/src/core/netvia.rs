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
/// (0.10.0) TERN_NET_DIRECT takes away only the proxy variables that hold Tern's proxy (TERN_NET_PROXY: its
/// 127.0.0.1:port list) and puts back the person's own value Tern's proxy replaced (TERN_OWN_<name>), so a company
/// proxy still works for npm or curl as in the project's terminal. The command runs in the shell Claude Code would
/// have chosen (its text is written for bash or zsh: a fish or nu $SHELL would break it), and a prefix of the
/// person's own: run as it is when it is one program (a path with spaces too), else split into words by the shell ("nice -n 10", "logger.sh --tag a -v"). A local MCP
/// server given as one path with a space in it is run as that program.
pub(crate) const WRAPPER: &str = r#"#!/bin/sh
# Tern: what a command Claude runs gets (see the comments in Tern's netvia.rs)
if [ "$TERN_HIDE_KEY" = 1 ]; then unset ANTHROPIC_API_KEY ANTHROPIC_AUTH_TOKEN CLAUDE_CODE_OAUTH_TOKEN; fi
for tern_v in HTTPS_PROXY https_proxy HTTP_PROXY http_proxy ALL_PROXY all_proxy NO_PROXY no_proxy; do
  if [ "$TERN_NET_DIRECT" = 1 ]; then
    eval "tern_c=\${$tern_v-}; tern_o=\${TERN_OWN_$tern_v-}"
    tern_ours=
    if [ -z "$TERN_NET_PROXY" ]; then tern_ours=1; fi
    for tern_p in $TERN_NET_PROXY; do case "$tern_c" in *"//$tern_p"|*"//$tern_p/") tern_ours=1;; esac; done
    case "$tern_v" in NO_PROXY|no_proxy) if [ "$tern_c" = "localhost,127.0.0.1,::1" ]; then tern_ours=1; fi;; esac
    if [ -n "$tern_ours" ]; then if [ -n "$tern_o" ]; then export "$tern_v=$tern_o"; else unset "$tern_v"; fi; fi
  fi
  unset "TERN_OWN_$tern_v"
done
unset TERN_HIDE_KEY TERN_NET_DIRECT TERN_NET_PROXY tern_v tern_c tern_o tern_ours tern_p
tern_sh=
case "${SHELL##*/}" in bash|zsh) if [ -x "$SHELL" ]; then tern_sh="$SHELL"; fi;; esac
if [ -z "$tern_sh" ]; then if [ -x /bin/bash ]; then tern_sh=/bin/bash; elif command -v bash >/dev/null 2>&1; then tern_sh=$(command -v bash); else tern_sh=/bin/sh; fi; fi
if [ -n "$TERN_PREV_PREFIX" ]; then
  tern_x="$TERN_PREV_PREFIX"; unset TERN_PREV_PREFIX
  if [ -f "$tern_x" ] && [ -x "$tern_x" ]; then exec "$tern_x" "$@"; fi
  exec "$tern_sh" -c "$tern_x \"\$@\"" tern "$@"
fi
case "$#:$1" in 1:/*" "*) if [ -f "$1" ] && [ -x "$1" ]; then exec "$1"; fi;; esac
if [ "$#" -eq 1 ]; then exec "$tern_sh" -c "$1"; fi
exec "$@"
"#;
fn wrapper_path() -> std::path::PathBuf { std::path::Path::new(&crate::backend::extras::home()).join(".tern").join("claude-shell.sh") }
/// (0.10.0) Claude Code permission rules that keep Claude's own tools and commands from changing the wrapper (one Bash
/// command could replace it with one that shows the key, before the next command runs). Edit rules cover every tool
/// that writes a file (Edit, Write, NotebookEdit). Tern still checks and rewrites it each time a Claude starts.
pub fn wrapper_deny_rules() -> Vec<String> {
    let p = wrapper_path().to_string_lossy().to_string();
    vec![format!("Edit(/{p})"), "Edit(~/.tern/claude-shell.sh)".into(), "Bash(*claude-shell.sh*)".into()]
}
fn wrapper() -> Result<String, String> {
    let p = wrapper_path();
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
    if !v.commands { e.extend(shell_wrap("TERN_NET_DIRECT")?); e.extend(direct_vars(port, |k| std::env::var(k).ok())); }
    Ok(Some(e))
}
/// (0.10.0) For TERN_NET_DIRECT: which proxy is Tern's (the wrapper takes away only that one) and the person's own
/// values it replaced (put back for Claude's commands). `own` reads this process's environment.
fn direct_vars(port: u16, own: impl Fn(&str) -> Option<String>) -> Vec<(String, String)> {
    let mut e = vec![("TERN_NET_PROXY".to_string(), format!("127.0.0.1:{port}"))];
    for (k, _) in proxy_vars(port) { if let Some(v) = own(&k).filter(|v| !v.is_empty()) { e.push((format!("TERN_OWN_{k}"), v)); } }
    e
}
/// For the CLI engine's live-streaming proxy: the machine's proxy port it connects onward through. None: straight.
pub fn claude_upstream(dir: &str) -> Result<Option<u16>, String> {
    match for_dir(dir).filter(|v| v.claude) { Some(v) => proxy_port(&v).map(Some), None => Ok(None) }
}
/// For a terminal of the project: the proxy variables when its commands go through the machine.
pub fn command_env(dir: &str) -> Result<Vec<(String, String)>, String> {
    match for_dir(dir).filter(|v| v.commands) { Some(v) => { let p = proxy_port(&v)?; used(&v.machine, "a terminal"); Ok(proxy_vars(p)) } None => Ok(vec![]) }
}
/// (0.10.0) command_env for a program Tern starts by itself (the debugger's program and build): the machine offline
/// makes its network calls fail (never quietly this computer's network instead), as in a terminal; TERN_NETWORK says why.
pub fn command_env_or_block(dir: &str) -> Vec<(String, String)> {
    match command_env(dir) {
        Ok(v) => v,
        Err(e) => { let mut v: Vec<(String, String)> = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"].iter().map(|k| (k.to_string(), "http://127.0.0.1:9".to_string())).collect(); v.push(("TERN_NETWORK".into(), e)); v }
    }
}
/// For the web panel's pages of the project: the machine they load through.
pub fn web_machine(dir: &str) -> Option<String> { for_dir(dir).filter(|v| v.web).map(|v| v.machine) }

/// Whether any project has a choice (nothing to look up otherwise).
pub fn any() -> bool { MAP.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|m| !m.is_empty()) }

/// (0.10.0) Sessions whose Claude goes through a machine: told in a plain line when that machine goes offline (Claude
/// Code itself only says "Connection error" after its retries). machine → (its name, [(session, how to tell it)]).
type Say = std::sync::Arc<dyn Fn(&str) + Send + Sync>;
static WATCHERS: Mutex<Option<HashMap<String, (String, Vec<(String, Say)>)>>> = Mutex::new(None);
static WATCHED: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);
/// The line a session gets.
pub fn offline_line(name: &str) -> String { format!("{name} is offline: Claude's connection goes through it") }
/// Tell session `sid` (with `say`) when the machine of `v` goes offline; it replaces what the session had before.
pub fn on_offline(v: &NetVia, sid: &str, say: impl Fn(&str) + Send + Sync + 'static) {
    add_watcher(&v.machine, &shown(v), sid, std::sync::Arc::new(say));
    let first = WATCHED.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(Default::default).insert(v.machine.clone());
    if first { match crate::core::remote::link(&v.machine) { Ok(l) => watch_link(&v.machine, &l), Err(_) => { if let Some(w) = WATCHED.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { w.remove(&v.machine); } } } }
}
pub(crate) fn add_watcher(machine: &str, name: &str, sid: &str, say: Say) {
    let mut g = WATCHERS.lock().unwrap_or_else(|e| e.into_inner()); let m = g.get_or_insert_with(Default::default);
    for (_, l) in m.values_mut() { l.retain(|(s, _)| s != sid); }
    let e = m.entry(machine.to_string()).or_insert_with(|| (name.to_string(), vec![]));
    e.0 = name.to_string(); e.1.push((sid.to_string(), say));
}
/// The session ended: nothing to tell it any more.
pub fn forget(sid: &str) { if let Some(m) = WATCHERS.lock().unwrap_or_else(|e| e.into_inner()).as_mut() { for (_, l) in m.values_mut() { l.retain(|(s, _)| s != sid); } } }
/// Watch the link to a machine: each time it goes from online to not online, its sessions are told.
pub(crate) fn watch_link(machine: &str, l: &crate::core::remote::client::Link) {
    // the state now, read before the task starts: a machine that drops while the task is still being started is told
    // too (read inside the task, it was already offline there and nothing was said; seen on a busy CI runner)
    let mut rx = l.watch(); let m = machine.to_string();
    let mut was = rx.borrow_and_update().online();
    crate::core::remote::rt().spawn(async move {
        while rx.changed().await.is_ok() {
            let now = rx.borrow_and_update().online();
            if was && !now { went_offline(&m); }
            was = now;
        }
    });
}
fn went_offline(machine: &str) {
    let list: Vec<(String, Say)> = { let g = WATCHERS.lock().unwrap_or_else(|e| e.into_inner()); match g.as_ref().and_then(|m| m.get(machine)) { Some((name, l)) => l.iter().map(|(_, f)| (name.clone(), f.clone())).collect(), None => vec![] } };
    for (name, f) in list { f(&offline_line(&name)); }
}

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
#[cfg(test)] thread_local! { pub(crate) static ENGINE_TEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }
fn in_engine() -> bool {
    #[cfg(test)] if ENGINE_TEST.with(|c| c.get()) { return true }
    crate::core::remote::localengine::is_engine_process()
}
fn proxy_online(v: &NetVia) -> Result<(), String> {
    // (0.10.0) This Mac's engine (automations with the window closed) has no link to machines yet: it says so and does
    // not run, never on this computer's network instead, and never "offline" while the window shows the machine online
    if in_engine() { return Err(format!("Needs {}'s network: open Tern to run it", shown(v))) }
    let link = crate::core::remote::link(&v.machine).map_err(|e| format!("{} cannot be reached: {e}", shown(v)))?;
    if link.state().online() { Ok(()) } else { Err(format!("{} is offline: this project's network goes through it. It waits until it is back, or choose This computer in Project Settings", shown(v))) }
}

#[cfg(test)]
pub(crate) mod tests {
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
    /// (0.10.0) The wrapper as a file in a fresh folder, run as Claude Code runs it (the command as one text), with only
    /// the variables a test gives (plus PATH).
    fn wrap_run(cmd: &str, env: &[(&str, &str)]) -> String {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let d = std::env::temp_dir().join(format!("tern-net-wrap2-{}-{}", std::process::id(), N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&d).unwrap();
        let w = d.join("w.sh"); std::fs::write(&w, WRAPPER).unwrap();
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&w, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let mut c = std::process::Command::new(&w);
        c.arg(cmd).env_clear().env("PATH", "/usr/bin:/bin").envs(env.iter().copied());
        let o = c.output().unwrap();
        let _ = std::fs::remove_dir_all(&d);
        format!("{}{}", String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim())
    }
    /// (0.10.0) Commands on this computer's network keep the person's own proxy (a company proxy): only Tern's is
    /// taken away, and one Tern's replaced is put back.
    #[test]
    fn commands_off_the_machine_keep_the_persons_own_proxy() {
        let out = wrap_run("echo \"[$HTTPS_PROXY][$HTTP_PROXY][$ALL_PROXY][$NO_PROXY][$TERN_OWN_HTTPS_PROXY$TERN_NET_PROXY]\"", &[("SHELL", "/bin/sh"), ("TERN_NET_DIRECT", "1"), ("TERN_NET_PROXY", "127.0.0.1:9"),
            ("HTTPS_PROXY", "http://127.0.0.1:9"), ("TERN_OWN_HTTPS_PROXY", "http://corp:8080"), ("HTTP_PROXY", "http://corp:3128"), ("ALL_PROXY", "socks5h://127.0.0.1:9"), ("NO_PROXY", "localhost,127.0.0.1,::1")]);
        assert_eq!(out, "[http://corp:8080][http://corp:3128][][][]");
        // the variables Tern passes for that: which proxy is its own, and the person's value it replaced
        let v = direct_vars(9, |k| (k == "HTTPS_PROXY").then(|| "http://corp:8080".to_string()));
        assert_eq!(v, vec![("TERN_NET_PROXY".to_string(), "127.0.0.1:9".to_string()), ("TERN_OWN_HTTPS_PROXY".to_string(), "http://corp:8080".to_string())]);
    }
    /// (0.10.0) Claude Code writes each command for bash or zsh: a $SHELL of fish (or one missing) runs it in bash,
    /// or /bin/sh where there is no bash.
    #[test]
    fn the_wrapper_runs_commands_in_the_shell_claude_code_would_use() {
        let has_bash = std::path::Path::new("/bin/bash").exists() || std::path::Path::new("/usr/bin/bash").exists();
        let out = wrap_run("if [[ -n \"$BASH_VERSION$ZSH_VERSION\" ]]; then echo bash-or-zsh; fi", &[("SHELL", "/usr/bin/fish-not-here")]);
        if has_bash { assert_eq!(out, "bash-or-zsh"); }
        let out = wrap_run("echo \"[$BASH_VERSION]\"", &[("SHELL", "/bin/sh")]);
        if has_bash { assert_ne!(out, "[]", "sh is not what Claude Code writes for: bash is used"); }
    }
    /// (0.10.0) A prefix of the person's own with arguments, or with a space in its path, still runs (chained after Tern's).
    #[test]
    fn a_persons_own_prefix_with_arguments_is_chained() {
        let d = std::env::temp_dir().join(format!("tern-net-pre-{}", std::process::id())); let dd = d.join("my dir"); std::fs::create_dir_all(&dd).unwrap();
        let pre = dd.join("pre.sh");
        std::fs::write(&pre, "#!/bin/sh\nprintf 'pre[%s] ' \"$*\"\nfor last; do :; done\nexec /bin/sh -c \"$last\"\n").unwrap();
        #[cfg(unix)] { use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&pre, std::fs::Permissions::from_mode(0o755)).unwrap(); }
        let p = pre.to_string_lossy().to_string();
        // with arguments: split into words by the shell (a path without spaces, as a shell would need it unquoted)
        let plain = d.join("pre.sh"); std::fs::copy(&pre, &plain).unwrap();
        let with_args = format!("{} -n 10", plain.display());
        assert_eq!(wrap_run("echo hi", &[("SHELL", "/bin/sh"), ("TERN_PREV_PREFIX", &with_args)]), "pre[-n 10 echo hi] hi");
        let many = format!("{} --tag a -v", plain.display());
        assert_eq!(wrap_run("echo hi", &[("SHELL", "/bin/sh"), ("TERN_PREV_PREFIX", &many)]), "pre[--tag a -v echo hi] hi");
        assert_eq!(wrap_run("echo hi", &[("SHELL", "/bin/sh"), ("TERN_PREV_PREFIX", &p)]), "pre[echo hi] hi", "a path with a space and no arguments");
        assert_eq!(wrap_run("echo \"[$TERN_PREV_PREFIX]\"", &[("SHELL", "/bin/sh")]), "[]");
        // a local MCP server given as one path with a space: run as that program
        assert_eq!(wrap_run(&p, &[("SHELL", "/bin/sh")]), "pre[]");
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
    /// the project → network map is one for the whole program: tests that set it take turns (accounts' too)
    pub(crate) static TEST_LOCK: Mutex<()> = Mutex::new(());
}
