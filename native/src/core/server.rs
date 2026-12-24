//! Tern Server: Tern without its window, serving your projects to Tern on your laptop (and, later, a tablet).
//! The same program as the app: on Linux it is installed as `tern-server` (built without the window); on a Mac it is
//! `Tern.app/Contents/MacOS/Tern --server`. Everything it keeps is in ~/.tern/server (its ID key, the devices let
//! in, pairing, passwords of stored database connections, its log).
//!
//!   tern-server run             serve (what the service runs)
//!   tern-server pair            a one-time pairing string (and QR code) to let a device in
//!   tern-server devices         the devices let in;  tern-server remove <name or ID>
//!   tern-server status          running or not, ID, address, devices, Claude Code
//!   tern-server doctor          what this machine has and lacks (Claude Code, git, shell, port, service)
//!   tern-server logs            the last lines of its log
//!   tern-server service install|uninstall|status    start with the machine (systemd, launchd, or a plain start)
//!   tern-server update          the newest Tern Server from GitHub, checked, swapped in, restarted
//!   tern-server port <n> | relays on|off     its network settings
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FLAG: &str = "--server";
pub const DEFAULT_PORT: u16 = 47490;

/// Where a Tern Server keeps everything (TERN_SERVER_DIR, else ~/.tern/server).
pub fn dir() -> PathBuf {
    if let Ok(d) = std::env::var("TERN_SERVER_DIR") { return PathBuf::from(d) }
    // set up with its folder elsewhere (a codespace keeps it in /workspaces): a file next to the program says where,
    // so every tern-server command typed later finds the same server
    if let Some(d) = std::env::current_exe().ok().and_then(|e| std::fs::read_to_string(e.with_file_name("tern-server.dir")).ok()).map(|d| d.trim().to_string()).filter(|d| d.starts_with('/')) { return PathBuf::from(d) }
    Path::new(&std::env::var("HOME").unwrap_or_else(|_| "/".into())).join(".tern/server")
}
/// Its settings (server.json).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cfg {
    /// the UDP port it listens on (devices reach it at host:port)
    #[serde(default = "default_port")] pub port: u16,
    /// the TCP port webhooks of automations come in on (default 47491)
    #[serde(default, skip_serializing_if = "Option::is_none")] pub hook_port: Option<u16>,
    /// n0's lookup and relays too (reachable by its ID alone, through firewalls that block UDP)
    #[serde(default = "yes")] pub relays: bool,
    /// answer Macs on the same network that look for its ID
    #[serde(default)] pub lan: bool,
    /// update itself when a new version is out and nothing is running
    #[serde(default)] pub auto_update: bool,
    /// its name as devices see it (default: the machine's host name)
    #[serde(default)] pub name: Option<String>,
    /// the address devices reach it at (host or IP, with :port), for a server behind NAT (most cloud machines): put in
    /// pairing strings instead of the address of its own network card
    #[serde(default)] pub address: Option<String>,
    /// a browser for Claude (Playwright MCP, headless): every Claude session started here gets it (0.7.1)
    #[serde(default, skip_serializing_if = "std::ops::Not::not")] pub browser: bool,
}
fn default_port() -> u16 { DEFAULT_PORT }
fn yes() -> bool { true }
impl Default for Cfg { fn default() -> Self { Cfg { browser: false, port: DEFAULT_PORT, hook_port: None, relays: true, lan: false, auto_update: false, name: None, address: None } } }
pub fn load_cfg() -> Cfg { std::fs::read_to_string(dir().join("server.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
pub(in crate::core) fn save_cfg(c: &Cfg) -> Result<(), String> { std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?; std::fs::write(dir().join("server.json"), serde_json::to_string_pretty(c).unwrap_or_default()).map_err(|e| e.to_string()) }

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
fn stamp() -> String { std::process::Command::new("date").arg("+%Y-%m-%d %H:%M:%S").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default() }
/// A line in the server's log (server.log; the audit lines — who came in, who was refused — too).
pub fn log(line: &str) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(dir());
    let f = dir().join("server.log");
    // kept short: past 5 MB the older half goes
    if std::fs::metadata(&f).is_ok_and(|m| m.len() > 5 * 1024 * 1024) {
        // the newer half, from a line start (never inside a character)
        if let Ok(b) = std::fs::read(&f) { let mid = b.len() / 2; let cut = b[mid..].iter().position(|c| *c == b'\n').map(|i| mid + i + 1).unwrap_or(b.len()); let _ = std::fs::write(&f, &b[cut..]); }
    }
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(&f) { let _ = writeln!(fh, "{} {line}", stamp()); }
    // in a terminal also on the screen (a service's output file would only grow)
    if unsafe { libc::isatty(2) } == 1 { eprintln!("{line}"); }
}
fn pid_file() -> PathBuf { dir().join("server.pid") }
fn lock_file() -> PathBuf { dir().join("server.lock") }
/// The pid of the running server, if one runs: a server holds a lock on server.lock while it serves (a number in a
/// file left by a server that was killed, then given to another program after a reboot, never counts).
pub fn running_pid() -> Option<u32> {
    use std::os::unix::io::AsRawFd;
    let f = { use std::os::unix::fs::OpenOptionsExt; std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(lock_file()).ok()? };
    let held = unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0;
    if !held { unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_UN); } return None }
    std::fs::read_to_string(pid_file()).ok().and_then(|t| t.trim().parse().ok()).filter(|p| alive(*p))
}
/// Take the serving lock for this process (kept until it exits); false when another server holds it.
fn take_lock() -> bool {
    use std::os::unix::io::AsRawFd;
    let Ok(f) = ({ use std::os::unix::fs::OpenOptionsExt; std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).mode(0o600).open(lock_file()) }) else { return false };
    if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 { return false }
    std::mem::forget(f); // held for as long as this process runs
    true
}
/// SIGTERM / SIGINT: devices are told at once (they reconnect in a second, not after half a minute), then it ends.
static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
extern "C" fn on_stop(_: libc::c_int) { STOP.store(true, std::sync::atomic::Ordering::SeqCst); }
/// A process is there (signal 0: no `kill` command needed — a minimal Linux has none).
pub fn alive(pid: u32) -> bool {
    if pid == 0 || !unsafe { libc::kill(pid as libc::pid_t, 0) == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM) } { return false }
    // a process that ended but was not collected (a container whose first process collects nothing) is not running
    !std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|st| st.rsplit_once(')').is_some_and(|(_, rest)| rest.trim_start().starts_with('Z')))
}
/// Ask a process to stop (SIGTERM).
pub fn stop(pid: u32) { if pid > 0 { unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM); } }
}

/// The program: what `tern-server <command>` does. Its exit code.
pub fn main(args: &[String]) -> i32 {
    // everything of a server lives in its own folder (its key, the devices, passwords), apart from a Tern app's
    if std::env::var("TERN_NATIVE_STATE").is_err() { unsafe { std::env::set_var("TERN_NATIVE_STATE", dir().join("state.json")); } }
    let a: Vec<&str> = args.iter().skip(1).map(|s| s.as_str()).filter(|s| *s != FLAG).collect();
    // a command's output into `head` or `less` that closes early: it just stops (the server itself keeps the default)
    if a.first().is_some_and(|c| *c != "run") { unsafe { libc::signal(libc::SIGPIPE, libc::SIG_DFL); } }
    let r = match a.first().copied().unwrap_or("help") {
        "run" => run(),
        "pair" => pair(a.iter().position(|x| *x == "--for").and_then(|i| a.get(i + 1)).copied().unwrap_or("")),
        "devices" => devices(),
        "remove" => remove(a.get(1).copied().unwrap_or(""), a.iter().position(|x| *x == "--give-to").and_then(|i| a.get(i + 1)).copied().unwrap_or("")),
        "role" => set_role(a.get(1).copied().unwrap_or(""), a.get(2).copied().unwrap_or("")),
        "person" => people_cmd("person", &a),
        "suspend" | "resume" | "undo-remove" | "ends" => people_cmd(a[0], &a),
        "activity" => activity_cmd(a.get(1).copied().unwrap_or("")),
        "team" => team_cmd(&a),
        "key" => company_key(a.get(1).copied().unwrap_or("status")),
        "usage" => usage(),
        "status" => status(),
        "doctor" => doctor(),
        "logs" => { let t = std::fs::read_to_string(dir().join("server.log")).unwrap_or_default(); let lines: Vec<&str> = t.lines().collect(); println!("{}", lines[lines.len().saturating_sub(200)..].join("\n")); Ok(()) }
        "service" => crate::core::server_svc::service(a.get(1).copied().unwrap_or("status")),
        "update" => crate::core::server_svc::update(true),
        "port" => set_port(a.get(1).copied().unwrap_or("")),
        "hooks" => set_hooks(a.get(1).copied().unwrap_or("")),
        "browser" => browser_cmd(a.get(1).copied().unwrap_or("status")),
        "relays" => set_relays(a.get(1).copied().unwrap_or("")),
        "address" => set_address(a.get(1).copied().unwrap_or("")),
        "id" => { println!("{}", crate::core::remote::my_id()); Ok(()) }
        "version" | "--version" | "-V" => { println!("Tern Server {}", crate::core::update::current()); Ok(()) }
        _ => { println!("{}", HELP); Ok(()) }
    };
    match r { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } }
}
const HELP: &str = "Tern Server: your projects, terminals and Claude Code on this machine, worked on from Tern on your laptop.

  tern-server pair [--for <person>] let a device in: a one-time pairing string (and QR code), valid 10 minutes
  tern-server status               running or not, its ID and address, devices, Claude Code
  tern-server devices              the people and their devices let in
  tern-server person <device> <name>  the device belongs to that person (a person's devices share role and sessions)
  tern-server role <person> owner|member|viewer  owners change the server; members work; viewers open and watch
  tern-server suspend|resume <person>  pause a person (disconnected, sessions stopped, automations off; nothing deleted)
  tern-server remove <person or device> [--give-to <person>]  take a person out (undo within 20 days) or one device
  tern-server undo-remove <person> bring a removed person back (within 20 days)
  tern-server ends <device> <YYYY-MM-DD|never>  access ends that day (a contractor)
  tern-server activity [person]    who did what, newest first (never what was written)
  tern-server team [<setting> <value>]  the owner's settings: cap, sessions, idle, members-skip, members-update, members-switches, members-everything
  tern-server key set|clear|status the company's Claude API key for everyone (asked for, never on the command line)
  tern-server usage                Claude's cost per person this month (Claude Code's estimate)
  tern-server doctor               what this machine has and lacks
  tern-server logs                 the last lines of its log
  tern-server service install      start with the machine (uninstall | status)
  tern-server update               the newest version, checked and swapped in
  tern-server port <number>        the UDP port it listens on (default 47490)
  tern-server hooks <number>       the TCP port webhooks of automations come in on (default 47491)
  tern-server browser on|off|update  a browser for Claude here (Playwright, headless): Claude opens and checks pages
  tern-server relays on|off        n0's lookup and relays (reachable by ID alone, and through firewalls)
  tern-server address <host:port>  the address put in pairing strings (a server behind NAT: its public one; auto: its own)
  tern-server run                  serve now, in this terminal (what the service runs)";

/// The identity a Tern window made for this codespace's server (from TERN_SEED_<repo id>, a Codespaces secret, and its name): kept
/// as this server's key, so the window knows its ID before it starts.
/// The environment, and in a codespace also its secrets file (a shell opened later, or a restart, may not have them).
fn env_and_codespace() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = std::env::vars().collect();
    if std::env::var("CODESPACES").is_ok_and(|c| c == "true") {
        for l in std::fs::read_to_string("/workspaces/.codespaces/shared/.env").unwrap_or_default().lines() {
            if let Some((k, x)) = l.split_once('=') { if (k.starts_with("TERN_") || k == "CODESPACE_NAME") && !v.iter().any(|(a, _)| a == k) { v.push((k.to_string(), x.trim_matches('"').to_string())); } }
        }
    }
    v
}
fn adopt_codespace_identity(dir: &std::path::Path, env: &[(String, String)]) {
    let get = |p: &str| env.iter().find(|(k, _)| k.starts_with(p)).map(|(_, v)| v.trim().to_string());
    let Some(name) = get("CODESPACE_NAME").filter(|n| !n.is_empty()) else { return };
    // (0.7.4) the key this codespace got at its first start stays: Tern's devices find its ID on GitHub, and a new seed
    // (another device made a codespace) is for codespaces made from then on
    let (f, mark) = (dir.join("key"), dir.join("key.codespace"));
    if f.exists() && std::fs::read_to_string(&mark).is_ok_and(|m| m.trim() == name) { return }
    // a codespace from before 0.7.4 that devices already reached (they know its ID): its key stays too, whatever seed
    // another device wrote since
    if f.exists() && !mark.exists() && !crate::core::remote::auth::HostCfg::load_in(dir).trusted.is_empty() { let _ = std::fs::write(&mark, &name); log("this codespace keeps the identity its devices know"); return }
    // its first start (or one from before 0.7.4): its own key from the repository's seed (a Codespaces secret a Tern
    // window gave) and its name
    let Some(seed) = get("TERN_SEED_").and_then(|h| hex::decode(h).ok()).filter(|b| b.len() == 32) else { return };
    let b = crate::core::github::codespace_key(&seed, &name).to_bytes();
    let _ = std::fs::create_dir_all(dir);
    if !std::fs::read(&f).is_ok_and(|x| x == b) {
        let tmp = dir.join("key.tmp");
        if std::fs::write(&tmp, b).is_err() { return }
        { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600)); }
        if std::fs::rename(&tmp, &f).is_err() { return }
        log("this codespace's identity is the one Tern made for it");
    }
    let _ = std::fs::write(&mark, &name);
}
/// The devices a Tern window named in Codespaces secrets (the person's own): owners, let in before the server listens
/// (a device that knocks at once is never refused).
fn trust_codespace_devices(dir: &std::path::Path, env: &[(String, String)]) {
    let named: Vec<String> = env.iter().filter(|(k, _)| k.starts_with("TERN_TRUST_")).map(|(_, v)| v.trim().to_lowercase()).filter(|v| v.len() == 64 && v.chars().all(|c| c.is_ascii_hexdigit())).collect();
    // what GitHub says counts only at a start that was given the secrets (the repository's seed comes with them): a
    // restart of the server by itself (an update) has them taken out of its environment, and drops nobody
    let given = env.iter().any(|(k, _)| k.starts_with("TERN_SEED_"));
    let mut c = crate::core::remote::auth::HostCfg::load_in(dir);
    // (0.7.4) a device GitHub let in and taken out here since (tern-server remove, the devices list) stays out, until
    // it is paired by hand
    let removed: Vec<String> = c.via_github.iter().filter(|id| !c.trusted.iter().any(|t| &t.id == *id)).cloned().collect();
    for id in removed { if !c.gh_removed.contains(&id) { c.gh_removed.push(id); } }
    let trust: Vec<String> = named.into_iter().filter(|id| !c.gh_removed.contains(id)).collect();
    if given {
        // a device let in that way and forgotten since (its secret deleted in Tern: Forget) is let in no more; at the
        // first start with 0.7.4 (which kept no list before) that is every owner GitHub does not name
        let mut gone: Vec<String> = c.via_github.iter().filter(|id| !trust.contains(id)).cloned().collect();
        if !c.gh_listed { gone.extend(c.trusted.iter().filter(|t| (t.role == "owner" || t.role.is_empty()) && !trust.contains(&t.id)).map(|t| t.id.clone())); }
        gone.sort(); gone.dedup();
        c.trusted.retain(|t| !gone.contains(&t.id));
        c.via_github = trust.clone();
        c.gh_listed = true;
        if !gone.is_empty() { log(&format!("{} device(s) GitHub no longer names (forgotten in Tern) are let in no more", gone.len())); }
    }
    if trust.is_empty() && !given { return }
    let now = now_ms();
    for id in &trust { c.trust(id, "Your device (GitHub)", now); if let Some(t) = c.trusted.iter_mut().find(|t| &t.id == id) { t.role = "owner".into(); } if !c.via_github.contains(id) { c.via_github.push(id.clone()); } }
    c.save_in(dir);
    if !trust.is_empty() { log(&format!("{} device(s) of the codespace's owner let in", trust.len())); }
}
/// Serve until stopped.
fn run() -> Result<(), String> {
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(dir(), std::fs::Permissions::from_mode(0o700)); }
    if !take_lock() { return Err(format!("Tern Server runs already{}. tern-server status tells more.", running_pid().map(|p| format!(" (pid {p})")).unwrap_or_default())) }
    unsafe { libc::signal(libc::SIGTERM, on_stop as usize); libc::signal(libc::SIGINT, on_stop as usize); }
    if unsafe { libc::geteuid() } == 0 { log("warning: running as root — every paired device can do anything on this machine. Run it as a normal user (the projects' owner)."); }
    let cfg = load_cfg();
    // this Mac's engine (started by the window): reachable only from this Mac, and it stops when it has nothing to do
    let engine = crate::core::remote::localengine::is_engine_process();
    // in a codespace set up from Tern: the identity the device made for it (a Codespaces secret)
    let env = env_and_codespace();
    if !engine { adopt_codespace_identity(&crate::core::remote::dir(), &env); trust_codespace_devices(&crate::core::remote::dir(), &env); }
    // what the server starts (Claude, its shells) does not get them (the seed stands for this server)
    for (k, _) in std::env::vars().filter(|(k, _)| k.starts_with("TERN_SEED_") || k.starts_with("TERN_TRUST_") || k.starts_with("TERN_ID_")).collect::<Vec<_>>() { unsafe { std::env::remove_var(k); } }
    *crate::core::remote::SERVER_NET.lock().unwrap() = Some(crate::core::remote::ServerNet { port: cfg.port, relays: cfg.relays && !engine, loopback: engine });
    let name = cfg.name.clone().unwrap_or_else(crate::core::remote::computer_name);
    let host = crate::core::remote::serve_as_server(name.clone(), cfg.lan, move |e| {
        use crate::core::remote::host::HostEv;
        match e {
            HostEv::Joined { name, id } => log(&format!("connected: {name} ({})", short(&id))),
            HostEv::Left { name, id } => log(&format!("disconnected: {name} ({})", short(&id))),
            HostEv::Paired { name, id } => log(&format!("paired: {name} ({}) is let in from now on", short(&id))),
            HostEv::Refused { name, id, why } => log(&format!("refused: {name} ({}): {why}", short(&id))),
            HostEv::WrongPassword { name, .. } => log(&format!("refused: {name}: wrong password")),
            HostEv::UpdateWanted { name } => { log(&format!("{name} asked for an update: it comes when nothing runs here")); UPDATE_WANTED.store(true, std::sync::atomic::Ordering::Relaxed); }
            HostEv::Notice { title, text } => log(&format!("{title}: {text}")),
            HostEv::Ask { .. } | HostEv::AskEnded { .. } => {}
        }
    })?;
    // Claude's Tern tools on this machine reach the server here (their own process asks over this socket)
    crate::core::db::mcp::listen();
    // webhooks of the automations of its projects (/hook/<token>, on every address; behind NAT a tunnel brings them)
    crate::core::remote::serverauto::listen_hooks_on(host.inner_arc(), if engine { "127.0.0.1" } else { "0.0.0.0" }, cfg.hook_port.unwrap_or(47491));
    // runs (Agents → Runs): their queue and path move on here, with no device connected
    crate::core::remote::serverruns::start_beat(host.inner_arc());
    crate::core::remote::serverauto2::start_beat(host.inner_arc());
    // Claude's browser: a new Tern brings a newer one; it is offered, never downloaded by itself (0.18.2)
    if cfg.browser { match crate::core::browser::version_here() { None => log("Claude's browser is on but not installed: tern-server browser on"), Some(v) if v != crate::core::browser::PLAYWRIGHT_VERSION => log("Claude's browser has an update: tern-server browser update"), _ => {} } }
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    let _ = std::fs::write(dir().join("version"), crate::core::update::current());
    std::fs::write(pid_file(), std::process::id().to_string()).map_err(|e| e.to_string())?;
    let (mut idle_since, mut engine_look) = (now_ms(), 0u64);
    { let h = host.clone(); *BEFORE_RESTART.lock().unwrap() = Some(Box::new(move || { h.disconnect_all(); std::thread::sleep(std::time::Duration::from_millis(300)); })); }
    let addrs: Vec<String> = crate::core::remote::bound_addrs().iter().map(|a| a.to_string()).collect();
    log(&format!("Tern Server {} serving as \"{name}\" · ID {} · UDP {} ({}) · n0 relays {}", crate::core::update::current(), crate::core::remote::my_id(), cfg.port, addrs.join(", "), if cfg.relays { "on" } else { "off" }));
    let health = crate::core::claude_health::check();
    log(&format!("Claude Code: {}", health_words(&health)));
    // the device list follows `tern-server remove` (another process writes host.json)
    let hdir = crate::core::remote::dir();
    let mut seen = std::fs::metadata(hdir.join("host.json")).and_then(|m| m.modified()).ok();
    let mut last_update_look = now_ms();
    loop {
        for _ in 0..10 { if STOP.load(std::sync::atomic::Ordering::SeqCst) { break } std::thread::sleep(std::time::Duration::from_millis(200)); }
        let now = std::fs::metadata(hdir.join("host.json")).and_then(|m| m.modified()).ok();
        if now != seen { seen = now; host.reload(); }
        // an update a device asked for, or auto-update once an hour: when no Claude turn runs here
        let asked = UPDATE_WANTED.load(std::sync::atomic::Ordering::Relaxed);
        // this Mac's engine: a window, work, or an automation that is On keeps it; else it stops after a while, and
        // on a new version of Tern it stops as soon as nothing runs (the window starts the new one)
        if engine && now_ms().saturating_sub(engine_look) >= 15_000 {
            engine_look = now_ms();
            let inner = host.inner_arc();
            let (conn, busy) = (!host.connected().is_empty(), host.busy());
            let on = crate::core::remote::serverauto2::automations(&inner).iter().any(|a| a.on) && !crate::core::remote::serverauto2::paused(&inner);
            if conn || busy || on { idle_since = now_ms(); }
            if let Some(why) = crate::core::remote::localengine::should_stop(&dir(), conn, busy, on, idle_since, now_ms()) {
                log(&format!("the background engine stops: {why}"));
                let _ = std::fs::remove_file(crate::core::remote::localengine::restart_file(&dir()));
                STOP.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        // (0.11.0) every device is told 5 minutes before ("restarts in 5 minutes"); it still waits for Claude's turns and
        // for terminals that work (printed in the last 2 minutes)
        use std::sync::atomic::Ordering as O;
        let due = !engine && (asked || (load_cfg().auto_update && now_ms().saturating_sub(last_update_look) > 3600_000));
        if due && crate::core::remote::host::RESTART_AT.load(O::Relaxed) == 0 {
            if crate::core::server_svc::update_available() { crate::core::remote::host::RESTART_AT.store(now_ms() + 5 * 60_000, O::Relaxed); log("an update: devices are told it restarts in 5 minutes"); }
            else { last_update_look = now_ms(); if asked { log("update: up to date"); } UPDATE_WANTED.store(false, O::Relaxed); }
        }
        let said = crate::core::remote::host::RESTART_AT.load(O::Relaxed);
        // (terminals that keep printing, a dev server's log, hold it 30 minutes at most; Claude's turns always finish)
        if said != 0 && now_ms() >= said && !host.busy() && (!host.terminals_busy() || now_ms() >= said + 30 * 60_000) {
            crate::core::remote::host::RESTART_AT.store(0, O::Relaxed);
            last_update_look = now_ms(); UPDATE_WANTED.store(false, std::sync::atomic::Ordering::Relaxed);
            if let Err(e) = crate::core::server_svc::update(false) { if asked { log(&format!("update: {e}")); } }
        }
        if STOP.load(std::sync::atomic::Ordering::SeqCst) { log("stopping"); host.disconnect_all(); std::thread::sleep(std::time::Duration::from_millis(300)); let _ = std::fs::remove_file(pid_file()); return Ok(()) }
    }
}
/// What the server does before it restarts into an update (tell the devices, as on a stop).
pub static BEFORE_RESTART: std::sync::Mutex<Option<Box<dyn Fn() + Send>>> = std::sync::Mutex::new(None);
static UPDATE_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn short(id: &str) -> String { id.chars().take(10).collect() }
pub fn health_words(h: &crate::core::claude_health::Health) -> String {
    use crate::core::claude_health::Health;
    match h { Health::Ok { version } => format!("{version}, signed in"), Health::Missing => format!("not installed: {}", crate::core::claude_health::INSTALL), Health::Old { version } => format!("{version} is too old: claude update"), Health::SignedOut { version } => format!("{version}, not signed in: run  claude  in a terminal here (from Tern: a terminal of this server) and sign in") }
}

/// A pairing string: the ID, a one-time code and where to reach it, for "Connect to a server…" in Tern.
fn pair(person: &str) -> Result<(), String> {
    let cfg = load_cfg();
    let hdir = crate::core::remote::dir();
    let code = crate::core::remote::auth::new_pair_code_for(&hdir, now_ms(), person);
    if !person.trim().is_empty() { println!("For {}: the device paired with it is theirs.\n", person.trim()); }
    let id = crate::core::remote::my_id();
    let addr = cfg.address.clone().map(|a| if a.contains(':') { a } else { format!("{a}:{}", cfg.port) }).or_else(|| public_addr(cfg.port));
    let s = pairing_string(&id, &code, addr.as_deref());
    println!("Pairing string (valid 10 minutes, for one device):\n\n  {s}\n");
    if let Some(q) = qr(&s) { println!("{q}"); }
    println!("In Tern on your laptop: the globe in the project tab bar → Connect to a machine… → paste it (or type the ID and the code {code}).");
    if running_pid().is_none() { println!("\nTern Server is not running yet: tern-server service install (or tern-server run)."); }
    log("a pairing code was made");
    Ok(())
}
/// (0.11.0) A pairing string for a person, made from the Team page (the owner's device asks the running server).
pub fn pairing_for(hdir: &std::path::Path, id: &str, person: &str) -> String {
    let cfg = load_cfg();
    let code = crate::core::remote::auth::new_pair_code_for(hdir, now_ms(), person);
    let addr = cfg.address.clone().map(|a| if a.contains(':') { a } else { format!("{a}:{}", cfg.port) }).or_else(|| public_addr(cfg.port));
    pairing_string(id, &code, addr.as_deref())
}
/// "tern-pair:<ID>:<CODE>[:<host:port>]"
pub fn pairing_string(id: &str, code: &str, addr: Option<&str>) -> String { match addr { Some(a) => format!("tern-pair:{id}:{code}:{a}"), None => format!("tern-pair:{id}:{code}") } }
/// The parts of a pairing string (or of an ID and a code typed apart).
pub fn parse_pairing(s: &str) -> Option<(String, String, Option<String>)> {
    let s = s.trim();
    let rest = s.strip_prefix("tern-pair:")?;
    let mut it = rest.splitn(3, ':');
    let id = it.next()?.to_string(); let code = it.next()?.to_string(); let addr = it.next().map(|a| a.to_string()).filter(|a| !a.is_empty());
    (id.len() == 64 && id.chars().all(|c| c.is_ascii_hexdigit())).then_some((id, crate::core::remote::auth::normal_code(&code), addr))
}
/// The address others reach this machine at: its outward IPv4 (the address of the interface with the default route).
fn public_addr(port: u16) -> Option<String> {
    let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("1.1.1.1:53").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    (!ip.is_loopback() && !ip.is_unspecified()).then(|| format!("{ip}:{port}"))
}
/// A QR code drawn with half blocks (two rows per line), for a phone or tablet camera.
fn qr(s: &str) -> Option<String> {
    let code = qrcode::QrCode::new(s.as_bytes()).ok()?;
    let w = code.width(); let c = code.to_colors();
    let dark = |x: i32, y: i32| x >= 0 && y >= 0 && (x as usize) < w && (y as usize) < w && c[y as usize * w + x as usize] == qrcode::Color::Dark;
    let mut out = String::new();
    let mut y = -2;
    while y < w as i32 + 2 { for x in -2..w as i32 + 2 { out.push(match (dark(x, y), dark(x, y + 1)) { (true, true) => ' ', (true, false) => '▄', (false, true) => '▀', (false, false) => '█' }); } out.push('\n'); y += 2; }
    Some(out)
}

fn devices() -> Result<(), String> {
    let c = crate::core::remote::host_cfg();
    if c.trusted.is_empty() { println!("No device is let in yet: tern-server pair"); return Ok(()) }
    for t in &c.trusted { println!("{:<16} {:<24} {}  {:<6}{}  added {}  last seen {}", t.who(), t.name, short(&t.id), if t.role.is_empty() { "owner" } else { t.role.as_str() }, if t.suspended { " (suspended)" } else if t.ends_ms != 0 { " (ends)" } else { "" }, ago(t.added_ms), if t.last_ms == 0 { "never".into() } else { ago(t.last_ms) }); }
    Ok(())
}
fn ago(ms: u64) -> String { let s = now_ms().saturating_sub(ms) / 1000; if s < 120 { "just now".into() } else if s < 7200 { format!("{} min ago", s / 60) } else if s < 172800 { format!("{} h ago", s / 3600) } else { format!("{} days ago", s / 86400) } }
/// (0.11.0) A person by their name, or the person of a device named or given by ID.
fn person_named(c: &crate::core::remote::auth::HostCfg, who: &str) -> Option<String> {
    let w = who.trim().to_lowercase();
    if w.is_empty() { return None }
    c.trusted.iter().find(|t| t.who().to_lowercase() == w).or_else(|| c.trusted.iter().find(|t| t.name.to_lowercase() == w || t.id.starts_with(&w))).map(|t| t.who().to_string())
}
fn device_named(c: &crate::core::remote::auth::HostCfg, who: &str) -> Option<String> { let w = who.trim().to_lowercase(); (!w.is_empty()).then(|| c.trusted.iter().find(|t| t.name.to_lowercase() == w || t.id.starts_with(&w)).map(|t| t.id.clone())).flatten() }
fn set_role(who: &str, role: &str) -> Result<(), String> {
    if who.trim().is_empty() || !["owner", "member", "viewer"].contains(&role) { return Err("tern-server role <person or device> owner|member|viewer (tern-server devices lists them)".into()) }
    let hdir = crate::core::remote::dir();
    let Some(p) = person_named(&crate::core::remote::auth::HostCfg::load_in(&hdir), who) else { return Err(format!("No person or device \"{who}\" (tern-server devices lists them)")) };
    let mut r = Ok(()); let mut n = 0;
    crate::core::remote::auth::HostCfg::edit_in(&hdir, |c| { r = c.set_role(&p, role); n = c.devices_of(&p).len(); });
    r?;
    println!("{n} device(s) now {role}{}", if role == "member" { ": their sessions use their own Claude API key or the company key, never this server's own login" } else { "" });
    Ok(())
}
fn company_key(op: &str) -> Result<(), String> {
    use crate::core::remote::host::{company_key, COMPANY_KEY};
    match op {
        "set" => {
            // asked for, not typed on the command line (it would stay in the shell's history)
            eprint!("The company's Claude API key (from console.anthropic.com; input hidden): ");
            let k = read_hidden()?;
            if !k.trim().starts_with("sk-ant-") || k.trim().len() < 30 { return Err("That does not look like a Claude API key (they start with sk-ant-, from console.anthropic.com)".into()) }
            crate::core::db::keychain::set(COMPANY_KEY, k.trim())?;
            println!("\nSet. Sessions of devices without their own key use it (a running Claude keeps what it started with).");
            Ok(())
        }
        "clear" => { crate::core::db::keychain::set(COMPANY_KEY, "")?; println!("Cleared: members need their own key now"); Ok(()) }
        _ => { println!("{}", if company_key().is_some() { "A company key is set (kept in this server's private secrets file)" } else { "No company key: owners use this server's Claude login, members their own key" }); Ok(()) }
    }
}
fn read_hidden() -> Result<String, String> {
    use std::io::BufRead;
    let tty = std::io::IsTerminal::is_terminal(&std::io::stdin());
    let mut t: libc::termios = unsafe { std::mem::zeroed() };
    if tty { unsafe { libc::tcgetattr(0, &mut t); let mut q = t; q.c_lflag &= !libc::ECHO; libc::tcsetattr(0, libc::TCSANOW, &q); } }
    let mut line = String::new(); let r = std::io::stdin().lock().read_line(&mut line);
    if tty { unsafe { libc::tcsetattr(0, libc::TCSANOW, &t); } }
    r.map_err(|e| e.to_string())?; Ok(line.trim().to_string())
}
fn usage() -> Result<(), String> {
    let v: serde_json::Value = std::fs::read_to_string(dir().join("remote/usage.json")).or_else(|_| std::fs::read_to_string(dir().join("usage.json"))).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let Some(months) = v.as_object().filter(|m| !m.is_empty()) else { println!("No Claude use recorded yet"); return Ok(()) };
    for (m, people) in months.iter().rev().take(3) {
        println!("{m}");
        for (_, p) in people.as_object().into_iter().flatten() { println!("  {:<28} ${:>8.2}  {} turns  ({})", p["name"].as_str().unwrap_or("?"), p["cost"].as_f64().unwrap_or(0.0), p["turns"].as_u64().unwrap_or(0), p["account"].as_str().unwrap_or("")); }
    }
    println!("(Claude Code's own estimate; the Anthropic Console has the real figures for API keys)");
    Ok(())
}
fn remove(who: &str, give_to: &str) -> Result<(), String> {
    if who.trim().is_empty() { return Err("tern-server remove <person or device> [--give-to <person>] (tern-server devices lists them)".into()) }
    let hdir = crate::core::remote::dir();
    // (0.11.0) a person: all their devices, undone within 20 days; their work stops or goes to the person given
    let c0 = crate::core::remote::auth::HostCfg::load_in(&hdir);
    if c0.trusted.iter().any(|t| !t.person.is_empty() && t.person.to_lowercase() == who.trim().to_lowercase()) {
        let p = person_named(&c0, who).unwrap_or_default();
        let to = if give_to.trim().is_empty() { String::new() } else { person_named(&c0, give_to).ok_or(format!("No person \"{give_to}\""))? };
        let mut r = Ok(vec![]);
        crate::core::remote::auth::HostCfg::edit_in(&hdir, |c| r = c.remove_person(&p, &to, now_ms()));
        let devs = r?;
        log(&format!("removed person: {p} ({} device{})", devs.len(), if devs.len() == 1 { "" } else { "s" }));
        println!("Removed {p} ({} device{}). {} Undo within 20 days: tern-server undo-remove {p}", devs.len(), if devs.len() == 1 { "" } else { "s" }, if to.is_empty() { "Their sessions stop and their automations are turned off." } else { "Their sessions and automations go to the person given." });
        return Ok(())
    }
    let w = who.to_lowercase();
    let mut n = 0;
    // under the same lock the running server takes for its own changes: never undone by a device connecting meanwhile
    crate::core::remote::auth::HostCfg::edit_in(&hdir, |c| { let before = c.trusted.len(); c.trusted.retain(|t| !(t.id.starts_with(&w) || t.name.to_lowercase() == w)); n = before - c.trusted.len(); });
    if n == 0 { return Err(format!("No device \"{who}\" (tern-server devices lists them)")) }
    log(&format!("removed: {who} ({n} device{})", if n == 1 { "" } else { "s" }));
    println!("Removed {n} device{}; {} disconnected at once if connected.", if n == 1 { "" } else { "s" }, if n == 1 { "it is" } else { "they are" });
    Ok(())
}
fn status() -> Result<(), String> {
    let cfg = load_cfg();
    match running_pid() { Some(p) => println!("Running (pid {p})"), None => println!("Not running (tern-server service install, or tern-server run)") }
    println!("Version  {}", crate::core::update::current());
    println!("Name     {}", cfg.name.clone().unwrap_or_else(crate::core::remote::computer_name));
    println!("ID       {}", crate::core::remote::my_id());
    println!("Address  {} (UDP)  · n0 relays {}", public_addr(cfg.port).unwrap_or(format!("port {}", cfg.port)), if cfg.relays { "on" } else { "off" });
    println!("Devices  {}", crate::core::remote::host_cfg().trusted.len());
    println!("Claude   {}", health_words(&crate::core::claude_health::check()));
    println!("Service  {}", crate::core::server_svc::service_state());
    Ok(())
}
fn doctor() -> Result<(), String> {
    let cfg = load_cfg();
    let have = |c: &str| std::process::Command::new(crate::core::fsx::login_shell()).args(["-lc", &format!("command -v {c}")]).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty());
    let line = |ok: bool, what: &str, note: String| println!("{} {what:<14} {note}", if ok { "✓" } else { "✗" });
    let h = crate::core::claude_health::check();
    line(h.ok(), "Claude Code", health_words(&h));
    line(have("git").is_some(), "git", have("git").unwrap_or("not found: Review, commits and worktrees need it".into()));
    line(true, "shell", format!("{} (Tern's own commands), {} (terminals)", crate::core::fsx::login_shell(), crate::core::fsx::user_shell()));
    let port_free = std::net::UdpSocket::bind(("0.0.0.0", cfg.port)).is_ok();
    line(port_free || running_pid().is_some(), "UDP port", format!("{}{}", cfg.port, if port_free { " (free)" } else if running_pid().is_some() { " (in use by Tern Server)" } else { " (in use by another program: tern-server port <n>)" }));
    line(true, "relays", if cfg.relays { "n0's lookup and relays: reachable by ID, and through firewalls that block UDP".into() } else { format!("off: devices need this machine's address and UDP {} open", cfg.port) });
    // programs some projects use: there or not, neither is wrong
    for (c, why) in [("docker", "the Docker view"), ("node", "JavaScript projects, Claude Code by npm")] { match have(c) { Some(p) => line(true, c, p), None => println!("– {c:<14} not found ({why})") } }
    line(true, "service", crate::core::server_svc::service_state());
    match (cfg.browser, crate::core::browser::missing()) {
        (false, _) => println!("– {:<14} off (tern-server browser on: Claude opens and checks pages here)", "browser"),
        (true, None) => line(true, "browser", "on: Playwright MCP with headless Chromium for every session".into()),
        (true, Some(m)) => line(false, "browser", format!("on, but {m}")),
    }
    // Claude's Tern tools (tern_run, databases, Docker…) reach the server through this socket
    if running_pid().is_some() {
        let sock = crate::core::db::mcp::socket_path();
        let ok = std::os::unix::net::UnixStream::connect(&sock).is_ok();
        line(ok, "Tern tools", if ok { "Claude's Tern tools reach the server".to_string() } else { format!("not reachable ({}): tern-server service restart", sock.display()) });
    }
    Ok(())
}
fn set_port(p: &str) -> Result<(), String> { let n: u16 = p.parse().map_err(|_| "tern-server port <1024–65535>".to_string())?; if n < 1024 { return Err("Use a port of 1024 or more".into()) } let mut c = load_cfg(); c.port = n; save_cfg(&c)?; println!("Port {n} (UDP). Restart Tern Server to use it: tern-server service restart"); Ok(()) }
/// Turn Claude's browser on (Playwright's Chromium installed first) or off. New sessions get it.
pub fn set_browser(on: bool, on_line: impl Fn(String)) -> Result<String, String> {
    // (turning it on is the person's yes to it)
    if on && !crate::core::browser::installed() { crate::core::installs::allow(&["browser"])?; crate::core::browser::install(&crate::core::installs::permit("browser")?, &Default::default(), &|l| on_line(l.to_string()))?; }
    let mut c = load_cfg(); c.browser = on; save_cfg(&c)?;
    Ok(if on { format!("Claude has a browser here: sessions started from now on get it (headless Chromium, nothing kept). {}", if cfg!(target_os = "linux") { crate::core::browser::DEPS_HINT } else { "" }) } else { "Claude's browser is off here (from the next session on)".into() })
}
fn browser_cmd(v: &str) -> Result<(), String> {
    match v {
        "on" => { println!("Installing Playwright's Chromium for Claude (as this user)…"); println!("{}", set_browser(true, |l| println!("  {l}"))?); Ok(()) }
        "off" => { println!("{}", set_browser(false, |_| {})?); Ok(()) }
        "update" => {
            if crate::core::browser::version_here().as_deref() == Some(crate::core::browser::PLAYWRIGHT_VERSION) { println!("Claude's browser is up to date."); return Ok(()) }
            crate::core::installs::allow(&["browser"])?; crate::core::browser::install(&crate::core::installs::permit("browser")?, &Default::default(), &|l| println!("  {l}"))?; println!("Claude's browser is updated: sessions started from now on use it."); Ok(())
        }
        _ => { let on = load_cfg().browser; println!("Claude's browser: {}{}", if on { "on" } else { "off" }, crate::core::browser::missing().map(|m| format!(" ({m})")).unwrap_or_default()); Ok(()) }
    }
}
/// The TCP port webhooks of automations come in on.
pub fn hook_port() -> u16 { load_cfg().hook_port.unwrap_or(47491) }
fn set_hooks(p: &str) -> Result<(), String> { let n: u16 = p.parse().map_err(|_| "tern-server hooks <1024–65535> (the TCP port webhooks of automations come in on)".to_string())?; if n < 1024 { return Err("Use a port of 1024 or more".into()) } let mut c = load_cfg(); c.hook_port = Some(n); save_cfg(&c)?; println!("Webhooks come in on TCP port {n} from the next start (tern-server service restart)"); Ok(()) }
fn set_address(v: &str) -> Result<(), String> { let mut c = load_cfg(); c.address = if v.is_empty() || v == "auto" { None } else { Some(v.to_string()) }; save_cfg(&c)?; println!("{}", match &c.address { Some(a) => format!("Pairing strings now say {a} (the address devices reach this server at)."), None => "Pairing strings say this machine's own address again.".into() }); Ok(()) }
fn set_relays(v: &str) -> Result<(), String> { let mut c = load_cfg(); c.relays = match v { "on" => true, "off" => false, _ => return Err("tern-server relays on|off".into()) }; save_cfg(&c)?; println!("n0 relays {v}. Restart Tern Server to use it: tern-server service restart"); Ok(()) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_pairing_string_carries_the_id_the_code_and_the_address() {
        let id = "a".repeat(64);
        let s = pairing_string(&id, "ABCD-EFGH-JKMN", Some("203.0.113.5:47490"));
        assert_eq!(parse_pairing(&s), Some((id.clone(), "ABCD-EFGH-JKMN".into(), Some("203.0.113.5:47490".into()))));
        assert_eq!(parse_pairing(&format!("  tern-pair:{id}:abcd efgh jkmn ")), Some((id.clone(), "ABCD-EFGH-JKMN".into(), None)), "typed by hand");
        assert_eq!(parse_pairing("tern-pair:short:ABCD"), None);
        assert!(qr(&s).is_some_and(|q| q.lines().count() > 10));
    }

    // ---- added by the 0.6.2 review ----
    /// Tests that point TERN_SERVER_DIR somewhere hold this.
    static DIR_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn with_dir<T>(name: &str, f: impl FnOnce(&Path) -> T) -> T {
        let _g = DIR_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let d = std::env::temp_dir().join(format!("tern-server-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        unsafe { std::env::set_var("TERN_SERVER_DIR", &d); }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&d)));
        unsafe { std::env::remove_var("TERN_SERVER_DIR"); }
        let _ = std::fs::remove_dir_all(&d);
        match r { Ok(v) => v, Err(e) => std::panic::resume_unwind(e) }
    }
    /// A pairing string with an IPv6 address or a host name keeps its address whole; one with no code, or an ID that
    /// is not 64 hex digits, is not a pairing string.
    #[test]
    fn a_pairing_string_keeps_an_ipv6_address_or_a_host_name_whole() {
        let id = "0123456789abcdef".repeat(4);
        assert_eq!(parse_pairing(&format!("tern-pair:{id}:ABCD-EFGH-JKMN:[2001:db8::7]:47490")), Some((id.clone(), "ABCD-EFGH-JKMN".into(), Some("[2001:db8::7]:47490".into()))));
        assert_eq!(parse_pairing(&format!("tern-pair:{id}:ABCD-EFGH-JKMN:dev.example.com:5000")), Some((id.clone(), "ABCD-EFGH-JKMN".into(), Some("dev.example.com:5000".into()))));
        assert_eq!(parse_pairing(&format!("tern-pair:{id}:ABCD-EFGH-JKMN:")), Some((id.clone(), "ABCD-EFGH-JKMN".into(), None)), "an empty address is no address");
        assert_eq!(parse_pairing(&format!("tern-pair:{id}")), None, "no code");
        assert_eq!(parse_pairing(&format!("tern-pair:{}:ABCD-EFGH-JKMN", "g".repeat(64))), None, "not hex");
        assert_eq!(parse_pairing(&id), None, "a bare ID is typed in the first box, not parsed as a pairing string");
    }
    /// server.json written by an older or newer Tern Server still loads (missing and unknown fields).
    #[test]
    fn the_settings_load_with_missing_and_unknown_fields() {
        with_dir("cfg", |d| {
            assert_eq!((load_cfg().port, load_cfg().relays), (DEFAULT_PORT, true), "no file: the defaults");
            std::fs::write(d.join("server.json"), r#"{"port": 5000, "later": {"x": 1}}"#).unwrap();
            let c = load_cfg();
            assert_eq!((c.port, c.relays, c.lan, c.auto_update), (5000, true, false, false));
            set_relays("off").unwrap(); set_port("6000").unwrap();
            let c = load_cfg(); assert_eq!((c.port, c.relays), (6000, false));
            assert!(set_port("80").is_err() && set_port("x").is_err() && set_relays("maybe").is_err());
        });
    }
    /// REVIEW 0.6.2, bug: past 5 MB `log` keeps the newer half with `&t[t.len() / 2..]`; when the middle byte is
    /// inside a letter of more than one byte (a device named "Zoë’s MacBook Pro", the "·" of the start line) that
    /// panics, the file is never shortened, and every later line panics too (the start line of `run` among them: the
    /// service then restarts for ever). A device not let in chooses its name, so anyone with the ID can cause it.
    #[test]
    fn the_log_is_shortened_at_any_length_of_non_ascii_text() {
        with_dir("log", |d| {
            let line = "2026-12-12 10:00:00 refused: Zoë’s MacBook Pro (3f9a1c22b7): no pairing code on the server\n";
            let mut t = line.repeat(5 * 1024 * 1024 / line.len() + 2);
            while t.is_char_boundary(t.len() / 2) { t.insert(0, 'x'); }
            std::fs::write(d.join("server.log"), &t).unwrap();
            log("connected: Laptop (0123456789)");
            let now = std::fs::read_to_string(d.join("server.log")).unwrap();
            assert!(now.len() < t.len(), "the older half went");
            // (another test's server may log into the same file meanwhile: the new line is among the last ones)
            assert!(now.lines().rev().take(20).any(|l| l.ends_with("connected: Laptop (0123456789)")), "and the new line is there");
        });
    }
    /// REVIEW 0.6.2, bug: `running_pid` believes any living process with the number in server.pid is Tern Server.
    /// The file stays after a reboot (nothing removes it when the server is stopped by a signal), so when that number
    /// belongs to another program then, `tern-server run` says "runs already" and the service restarts for ever; and
    /// `service restart` / `uninstall` / `update` send that other program SIGTERM.
    #[test]
    fn a_pid_file_left_from_before_a_reboot_is_not_a_running_server() {
        with_dir("pid", |d| {
            // process 1 (init / launchd) lives on every machine and is not Tern Server
            std::fs::write(d.join("server.pid"), "1").unwrap();
            assert_eq!(running_pid(), None, "another program's process number is not a running Tern Server");
        });
    }
    #[test]
    fn a_missing_or_ended_process_is_not_running() {
        with_dir("pid2", |d| {
            assert_eq!(running_pid(), None, "no file");
            std::fs::write(d.join("server.pid"), "not a number").unwrap(); assert_eq!(running_pid(), None);
            // a process that ended: its number is free again
            let mut c = std::process::Command::new("true").spawn().unwrap(); let pid = c.id(); let _ = c.wait();
            std::fs::write(d.join("server.pid"), pid.to_string()).unwrap();
            assert_eq!(running_pid(), None, "ended");
            // this process's number counts only while it holds the serving lock (a server serving)
            std::fs::write(d.join("server.pid"), std::process::id().to_string()).unwrap();
            assert_eq!(running_pid(), None, "a number without the lock");
            assert!(take_lock());
            assert_eq!(running_pid(), Some(std::process::id()));
        });
    }
}

#[cfg(test)]
mod v074 {
    use super::*;
    fn env(v: &[(&str, String)]) -> Vec<(String, String)> { v.iter().map(|(k, x)| (k.to_string(), x.clone())).collect() }
    /// 0.7.4: a codespace keeps the key it got at its first start. Another device's new seed (it made a codespace) is
    /// for codespaces made from then on: the ID every device found on GitHub stays right.
    #[test]
    fn a_codespace_keeps_the_key_of_its_first_start() {
        let d = std::env::temp_dir().join(format!("tern-v074-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let (s1, s2) = (hex::encode([1u8; 32]), hex::encode([2u8; 32]));
        adopt_codespace_identity(&d, &env(&[("TERN_SEED_7", s1.clone()), ("CODESPACE_NAME", "shop-a".into())]));
        let k1 = std::fs::read(d.join("key")).unwrap();
        assert_eq!(k1, crate::core::github::codespace_key(&[1u8; 32], "shop-a").to_bytes().to_vec());
        adopt_codespace_identity(&d, &env(&[("TERN_SEED_7", s2.clone()), ("CODESPACE_NAME", "shop-a".into())]));
        assert_eq!(std::fs::read(d.join("key")).unwrap(), k1, "a new seed changed the key of a codespace that had one");
        // one from before 0.7.4 (no mark): it takes the seed it finds, as then, and keeps it from now on
        let _ = std::fs::remove_file(d.join("key.codespace"));
        adopt_codespace_identity(&d, &env(&[("TERN_SEED_7", s2.clone()), ("CODESPACE_NAME", "shop-a".into())]));
        let k2 = std::fs::read(d.join("key")).unwrap();
        assert_eq!(k2, crate::core::github::codespace_key(&[2u8; 32], "shop-a").to_bytes().to_vec());
        adopt_codespace_identity(&d, &env(&[("TERN_SEED_7", s1), ("CODESPACE_NAME", "shop-a".into())]));
        assert_eq!(std::fs::read(d.join("key")).unwrap(), k2);
        let _ = std::fs::remove_dir_all(&d);
    }
    /// 0.7.4 (R7): a device forgotten in Tern (its TERN_TRUST secret deleted) is let in no more from the next start;
    /// a device paired by hand stays.
    #[test]
    fn a_device_forgotten_on_github_is_let_in_no_more() {
        let d = std::env::temp_dir().join(format!("tern-v074-trust-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let (a, b, hand) = ("a".repeat(64), "b".repeat(64), "c".repeat(64));
        let seed = ("TERN_SEED_7", hex::encode([1u8; 32]));
        trust_codespace_devices(&d, &env(&[seed.clone(), ("TERN_TRUST_AAAA", a.clone()), ("TERN_TRUST_BBBB", b.clone())]));
        crate::core::remote::auth::HostCfg::edit_in(&d, |c| c.trust(&hand, "Paired by hand", 1));
        let c = crate::core::remote::auth::HostCfg::load_in(&d);
        assert!(c.trusted.iter().any(|t| t.id == a) && c.trusted.iter().any(|t| t.id == b) && c.trusted.iter().any(|t| t.id == hand));
        trust_codespace_devices(&d, &env(&[seed.clone(), ("TERN_TRUST_AAAA", a.clone())]));
        let c = crate::core::remote::auth::HostCfg::load_in(&d);
        let ids: Vec<&str> = c.trusted.iter().map(|t| t.id.as_str()).collect();
        assert!(ids.contains(&a.as_str()) && !ids.contains(&b.as_str()) && ids.contains(&hand.as_str()), "{ids:?}");
        // a restart with no secrets (the server updated itself) changes nothing
        trust_codespace_devices(&d, &env(&[]));
        assert_eq!(crate::core::remote::auth::HostCfg::load_in(&d).trusted.len(), 2);
        trust_codespace_devices(&d, &env(&[seed]));
        let c = crate::core::remote::auth::HostCfg::load_in(&d);
        assert!(!c.trusted.iter().any(|t| t.id == a) && c.trusted.iter().any(|t| t.id == hand) && c.via_github.is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}

// ---------------------------------------------------------------- added by the 0.7.4 review (tests only)
// Here and not in core/github.rs because the two functions are private to this file. Findings: plans/review-0.7.4.md.
#[cfg(test)]
mod review_074 {
    use super::*;
    use crate::core::remote::auth::HostCfg;
    fn env(v: &[(&str, String)]) -> Vec<(String, String)> { v.iter().map(|(k, x)| (k.to_string(), x.clone())).collect() }
    fn dir(name: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("tern-rv074-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn ids(d: &std::path::Path) -> Vec<String> { HostCfg::load_in(d).trusted.iter().map(|t| format!("{} ({})", &t.id[..4], t.name)).collect() }

    /// REVIEW 0.7.4 (B4): a start of Tern Server that was not given the Codespaces secrets drops every device GitHub
    /// let in. `run()` takes TERN_SEED_ / TERN_TRUST_ out of the server's own environment (core/server.rs:217). A
    /// restart from inside then starts the new server with that environment: `restart_self` after an update a device
    /// asked for (core/server_svc.rs:139; the window asks whenever it is newer than the server), or
    /// `tern-server service restart` typed in a Tern terminal. The new server then knows the secrets only if
    /// `/workspaces/.codespaces/shared/.env` holds them (core/server.rs:161). NOT CHECKED LIVE (no codespace in this
    /// review): as far as the reviewer knows GitHub keeps the account's secrets in `.env-secrets` there, base64, not
    /// in `.env`. Before 0.7.4 a start without them changed nothing; now "GitHub names nobody" takes every device out:
    /// the person's devices are refused until the codespace itself starts again (what runs there stops).
    /// Scenario: a codespace started by GitHub (secrets in the environment), then the server restarts itself.
    /// Asserts: the device is still let in after the restart.
    #[test]
    fn review_074_a_restart_that_was_not_given_the_secrets_keeps_the_devices() {
        let d = dir("restart");
        let a = "a".repeat(64);
        let start = env(&[("CODESPACES", "true".into()), ("CODESPACE_NAME", "shop-a".into()), ("TERN_SEED_7", hex::encode([1u8; 32])), ("TERN_TRUST_AAAAAAAAAAAAAAAA", a.clone())]);
        adopt_codespace_identity(&d, &start);
        trust_codespace_devices(&d, &start);
        let before = ids(&d);
        // the environment as run() leaves it for whatever it starts, itself included
        let left: Vec<(String, String)> = start.iter().filter(|(k, _)| !(k.starts_with("TERN_SEED_") || k.starts_with("TERN_TRUST_") || k.starts_with("TERN_ID_"))).cloned().collect();
        adopt_codespace_identity(&d, &left);
        trust_codespace_devices(&d, &left);
        let after = ids(&d);
        let _ = std::fs::remove_dir_all(&d);
        println!("OBS let in when the codespace started: {before:?} · after the server restarted itself (its own environment, the secrets taken out): {after:?}");
        assert_eq!(before.len(), 1, "the set-up of the test");
        assert_eq!(after, before, "a restart that did not get the secrets was read as \"GitHub names nobody\": the person's device is refused until the codespace starts again");
    }

    /// REVIEW 0.7.4 (B5): Forget does not reach the devices a codespace let in before 0.7.4. Tern Server 0.7.3 kept no
    /// list of the devices that came from GitHub (`via_github` is new), so at its first start with 0.7.4 that list is
    /// empty and nothing is "gone": the forgotten device stays an owner of that codespace for good, also after every
    /// later start (it is never in `via_github`, so it is never dropped). This is the lost tablet the feature is for:
    /// every codespace that exists on the day of the update keeps it.
    /// Scenario: host.json as 0.7.3 left it (the Mac and the tablet, both from GitHub; the tablet's name is its own
    /// since it connected). The person updates, forgets the tablet, and the codespace starts.
    /// Asserts: the tablet is no longer let in.
    #[test]
    fn review_074_a_device_let_in_before_0_7_4_and_forgotten_is_let_in_no_more() {
        let d = dir("old");
        let (mac, tablet) = ("a".repeat(64), "b".repeat(64));
        HostCfg::edit_in(&d, |c| { c.trust(&mac, "Your device (GitHub)", 1); c.trust(&tablet, "Your device (GitHub)", 1); for t in c.trusted.iter_mut() { t.role = "owner".into(); } c.trust(&tablet, "Lost tablet", 2); });
        let start = env(&[("CODESPACES", "true".into()), ("CODESPACE_NAME", "shop-a".into()), ("TERN_SEED_7", hex::encode([1u8; 32])), ("TERN_TRUST_AAAAAAAAAAAAAAAA", mac.clone())]);
        trust_codespace_devices(&d, &start);
        let first = ids(&d);
        trust_codespace_devices(&d, &start);
        let second = ids(&d);
        let _ = std::fs::remove_dir_all(&d);
        println!("OBS after the first start with 0.7.4 (GitHub names only the Mac): {first:?} · after the next start: {second:?}");
        assert!(!second.iter().any(|x| x.starts_with("bbbb")), "the device forgotten in Tern is still let in, as an owner: {second:?}");
    }

    /// REVIEW 0.7.4 (R7; the second half of 0.7.3's R7, not closed): a device removed on the server
    /// (`tern-server remove`, or the devices list) is let in again, as an owner, at the next start, while its secret
    /// is on GitHub. `tern-server remove` says nothing about Forget.
    /// Asserts: a device taken out by hand is not put back by the next start.
    #[test]
    fn review_074_a_device_removed_on_the_server_is_not_let_in_again_by_the_next_start() {
        let d = dir("removed");
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let start = env(&[("CODESPACE_NAME", "shop-a".into()), ("TERN_SEED_7", hex::encode([1u8; 32])), ("TERN_TRUST_AAAAAAAAAAAAAAAA", a.clone()), ("TERN_TRUST_BBBBBBBBBBBBBBBB", b.clone())]);
        trust_codespace_devices(&d, &start);
        // tern-server remove bbbb (core/server.rs:373)
        HostCfg::edit_in(&d, |c| c.trusted.retain(|t| t.id != b));
        trust_codespace_devices(&d, &start);
        let after = ids(&d);
        let _ = std::fs::remove_dir_all(&d);
        println!("OBS after `tern-server remove` and the next start: {after:?}");
        assert!(!after.iter().any(|x| x.starts_with("bbbb")), "the removed device is an owner again: {after:?}");
    }

    /// REVIEW 0.7.4 (check): a codespace keeps its key when the seed changes, when the seed is missing at a start, and
    /// when the mark names another codespace (a folder copied from one) it takes its own.
    #[test]
    fn review_074_the_key_of_the_first_start_stays() {
        let d = dir("key");
        let e = |seed: Option<u8>, name: &str| { let mut v = vec![("CODESPACE_NAME", name.to_string())]; if let Some(s) = seed { v.push(("TERN_SEED_7", hex::encode([s; 32]))); } env(&v) };
        adopt_codespace_identity(&d, &e(Some(1), "shop-a"));
        let k1 = std::fs::read(d.join("key")).unwrap();
        adopt_codespace_identity(&d, &e(None, "shop-a"));
        adopt_codespace_identity(&d, &e(Some(2), "shop-a"));
        assert_eq!(std::fs::read(d.join("key")).unwrap(), k1);
        { use std::os::unix::fs::PermissionsExt; assert_eq!(std::fs::metadata(d.join("key")).unwrap().permissions().mode() & 0o777, 0o600); }
        // the same folder in another codespace: its own key, not the first one's
        adopt_codespace_identity(&d, &e(Some(2), "shop-b"));
        assert_eq!(std::fs::read(d.join("key")).unwrap(), crate::core::github::codespace_key(&[2u8; 32], "shop-b").to_bytes().to_vec());
        let _ = std::fs::remove_dir_all(&d);
    }
}

// ---------------------------------------------------------------- added by the 0.7.4 re-check (tests only)
// Findings: plans/review-0.7.4.md, "Re-check". The reproductions fail today; the one marked "check" passes.
// Run one: cargo test --no-default-features recheck_074_<name> -- --nocapture   (lines that start with OBS say what was seen)
#[cfg(test)]
mod recheck_074 {
    use super::*;
    use crate::core::remote::auth::HostCfg;
    fn env(v: &[(&str, String)]) -> Vec<(String, String)> { v.iter().map(|(k, x)| (k.to_string(), x.clone())).collect() }
    fn dir(name: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("tern-rc074-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn ids(d: &std::path::Path) -> Vec<String> { HostCfg::load_in(d).trusted.iter().map(|t| format!("{} ({}, {})", &t.id[..4], t.name, t.role)).collect() }

    /// RE-CHECK 0.7.4 (N1; R2 not closed): a codespace made by 0.7.3 loses its key at its first start with 0.7.4 when
    /// another device wrote a new seed meanwhile. Tern Server 0.7.3 kept the key but no `key.codespace` mark, so
    /// `adopt_codespace_identity` (core/server.rs:173-177) takes that start for a first one and makes the key again,
    /// from the seed on GitHub now: the tablet's. The Mac that made the codespace keeps its ID (the globe's entry, its
    /// own seed: R2's fix) and never gets an answer; the tablet is refused a guess (its seed is newer than the
    /// codespace: core/github.rs own_seed_for), see the test of the same name part in core/github.rs. The way there is
    /// the one Tern's own message names: on the tablet, shop-a "has no ID yet … or make a new codespace here".
    /// Scenario: /workspaces/.tern-server as 0.7.3 left it (the key from the Mac's seed, the Mac let in, no mark);
    /// the tablet made a codespace of the same repository (TERN_SEED is now the tablet's); shop-a starts.
    /// Asserts: shop-a still has the key its devices know.
    #[test]
    fn recheck_074_a_codespace_from_0_7_3_keeps_its_key_at_its_first_start_with_0_7_4() {
        let d = dir("oldkey");
        let (mac, tablet) = ("a".repeat(64), "b".repeat(64));
        let known = crate::core::github::codespace_key(&[1u8; 32], "shop-a").to_bytes().to_vec();
        std::fs::write(d.join("key"), &known).unwrap();
        HostCfg::edit_in(&d, |c| { c.trust(&mac, "Your device (GitHub)", 1); c.trust(&mac, "Mac", 2); for t in c.trusted.iter_mut() { t.role = "owner".into(); } });
        let start = env(&[("CODESPACES", "true".into()), ("CODESPACE_NAME", "shop-a".into()), ("TERN_SEED_7", hex::encode([2u8; 32])), ("TERN_TRUST_AAAAAAAAAAAAAAAA", mac.clone()), ("TERN_TRUST_BBBBBBBBBBBBBBBB_TABLET", tablet.clone())]);
        adopt_codespace_identity(&d, &start);
        trust_codespace_devices(&d, &start);
        let after = std::fs::read(d.join("key")).unwrap_or_default();
        let from_new_seed = after == crate::core::github::codespace_key(&[2u8; 32], "shop-a").to_bytes().to_vec();
        let let_in = ids(&d);
        let _ = std::fs::remove_dir_all(&d);
        println!("OBS shop-a's key after its first start with 0.7.4: the one its devices know: {} · made again from the seed another device wrote: {from_new_seed} · let in: {let_in:?}", after == known);
        assert!(after == known, "the codespace got a new identity from a seed that was written after it was made: the Mac that made it connects to an ID no server has, and the tablet is told it has no ID");
    }

    /// RE-CHECK 0.7.4 (N4; B5's fix): the first start with 0.7.4 drops an owner that was paired by hand. The release's
    /// own test (`v074::a_device_forgotten_on_github_is_let_in_no_more`, core/server.rs:578) had exactly this order (pair by hand, then the start) and
    /// asserted the device stays; the fix commit moved the pairing after the first start, where it becomes a member,
    /// and the test passes again. It is not among the four adjusted tests the fixes section names.
    /// Who has such a device: a Tern Server put in a codespace by hand (`tern-server pair`, 0.6.x on; the first device
    /// is the owner), or a member made owner with `tern-server role`; then the repository gets a seed (any codespace
    /// of it made from Tern) and the codespace starts. Only the server's log says it.
    /// Asserts: the owner paired by hand is still let in after the first start that was given GitHub's secrets.
    // Decided (0.7.4): kept as it is. At the first start with 0.7.4 every owner GitHub does not name goes, so a device
    // 0.7.3 let in and the person forgot (a lost tablet) is out; nothing tells it apart from an owner paired by hand
    // (its name became the device's own at its first connection). That owner pairs again (`tern-server pair`); the log
    // and the manual say so. See plans/review-0.7.4.md, re-check N4.
    #[test]
    #[ignore]
    fn recheck_074_an_owner_paired_by_hand_is_not_dropped_at_the_first_start_with_0_7_4() {
        let d = dir("hand");
        let (hand, a) = ("c".repeat(64), "a".repeat(64));
        HostCfg::edit_in(&d, |c| c.trust(&hand, "Work Mac (paired by hand)", 1));
        let before = ids(&d);
        let start = env(&[("CODESPACES", "true".into()), ("CODESPACE_NAME", "shop-a".into()), ("TERN_SEED_7", hex::encode([1u8; 32])), ("TERN_TRUST_AAAAAAAAAAAAAAAA", a.clone())]);
        trust_codespace_devices(&d, &start);
        let after = ids(&d);
        let _ = std::fs::remove_dir_all(&d);
        println!("OBS before the first start with 0.7.4: {before:?} · after: {after:?}");
        assert!(before.iter().any(|x| x.starts_with("cccc") && x.contains("owner")), "the set-up of the test: {before:?}");
        assert!(after.iter().any(|x| x.starts_with("cccc")), "the device paired by hand was taken out as \"forgotten in Tern\": GitHub never named it: {after:?}");
    }

    /// RE-CHECK 0.7.4 (check; R7's fix): a device taken out on the server stays out while GitHub names it, also after
    /// it was forgotten and added again in Tern (the lost tablet found: its Connect writes its secret again, the
    /// codespace starts again, and it is still refused; the dialog there offers "Start it again", which never helps:
    /// said in the re-check as a small thing). Pairing it by hand lets it in, and the next start makes it an owner.
    #[test]
    fn recheck_074_a_device_taken_out_on_the_server_comes_back_only_by_pairing_by_hand() {
        let d = dir("back");
        let (a, b) = ("a".repeat(64), "b".repeat(64));
        let seed = ("TERN_SEED_7", hex::encode([1u8; 32]));
        let both = env(&[("CODESPACE_NAME", "shop-a".into()), seed.clone(), ("TERN_TRUST_AAAAAAAAAAAAAAAA", a.clone()), ("TERN_TRUST_BBBBBBBBBBBBBBBB", b.clone())]);
        let only_a = env(&[("CODESPACE_NAME", "shop-a".into()), seed.clone(), ("TERN_TRUST_AAAAAAAAAAAAAAAA", a.clone())]);
        trust_codespace_devices(&d, &both);
        HostCfg::edit_in(&d, |c| c.trusted.retain(|t| t.id != b)); // tern-server remove
        trust_codespace_devices(&d, &both);
        trust_codespace_devices(&d, &only_a); // forgotten in Tern
        trust_codespace_devices(&d, &both); // added again in Tern (its next Connect), the codespace started again
        let named_again = ids(&d);
        HostCfg::edit_in(&d, |c| c.trust(&b, "Tablet", 9)); // tern-server pair
        let paired = ids(&d);
        trust_codespace_devices(&d, &both);
        let next = ids(&d);
        let c = HostCfg::load_in(&d);
        let _ = std::fs::remove_dir_all(&d);
        println!("OBS taken out, forgotten, added again in Tern: {named_again:?} · paired by hand: {paired:?} · the next start: {next:?} · kept out: {:?}", c.gh_removed);
        assert!(!named_again.iter().any(|x| x.starts_with("bbbb")), "{named_again:?}");
        assert!(paired.iter().any(|x| x.starts_with("bbbb")) && next.iter().any(|x| x.starts_with("bbbb") && x.contains("owner")) && c.gh_removed.is_empty(), "{paired:?} {next:?}");
    }
}

/// (0.11.0) `person`, `suspend`, `resume`, `undo-remove`, `ends`: written to the server's list; the running server does
/// the rest (disconnects, stops sessions, turns automations off) within 20 seconds.
fn people_cmd(cmd: &str, a: &[&str]) -> Result<(), String> {
    use crate::core::remote::auth::HostCfg;
    let hdir = crate::core::remote::dir();
    let c = HostCfg::load_in(&hdir);
    let arg = |i: usize| a.get(i).copied().unwrap_or("");
    let mut r: Result<String, String> = Ok(String::new());
    match cmd {
        "person" => { let d = device_named(&c, arg(1)).ok_or("tern-server person <device> <name> (tern-server devices lists them)")?; let n = a[2.min(a.len())..].join(" "); HostCfg::edit_in(&hdir, |c| r = c.set_person(&d, &n).map(|_| format!("Now {n}'s device"))); }
        "suspend" | "resume" => { let p = person_named(&c, arg(1)).ok_or(format!("tern-server {cmd} <person> (tern-server devices lists them)"))?; let on = cmd == "suspend"; HostCfg::edit_in(&hdir, |c| r = c.set_suspended(&p, on).map(|_| if on { format!("{p} suspended: disconnected, sessions stopped, automations off. Nothing deleted (tern-server resume {p}).") } else { format!("{p} can connect again; their automations turn on again.") })); }
        "undo-remove" => { let p = arg(1).trim().to_string(); HostCfg::edit_in(&hdir, |c| r = c.undo_remove(&p, now_ms()).map(|x| format!("{} is back ({} device{}); automations turned off at removal stay off.", x.person, x.devices.len(), if x.devices.len() == 1 { "" } else { "s" }))); }
        "ends" => {
            let d = device_named(&c, arg(1)).ok_or("tern-server ends <device> <YYYY-MM-DD|never>")?;
            let at = match arg(2) { "never" | "" => 0, day => jiff::civil::Date::strptime("%Y-%m-%d", day).ok().and_then(|d| d.to_zoned(jiff::tz::TimeZone::system()).ok()).map(|z| z.timestamp().as_millisecond() as u64).ok_or("A day as YYYY-MM-DD, or never")? };
            HostCfg::edit_in(&hdir, |c| r = c.set_ends(&d, at).map(|_| if at == 0 { "Its access never ends".into() } else { format!("Its access ends {}", arg(2)) }));
        }
        _ => return Err(HELP.into()),
    }
    let said = r?;
    log(&format!("{cmd}: {}", a[1..].join(" ")));
    println!("{said}");
    Ok(())
}
/// (0.11.0) The activity log, newest first.
fn activity_cmd(person: &str) -> Result<(), String> {
    let t = std::fs::read_to_string(crate::core::remote::dir().join("activity.jsonl")).unwrap_or_default();
    let mut n = 0;
    for v in t.lines().rev().filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok()).filter(|v| person.is_empty() || v["person"].as_str().is_some_and(|p| p.eq_ignore_ascii_case(person))).take(200) {
        let at = v["at"].as_u64().unwrap_or(0);
        let when = jiff::Timestamp::from_millisecond(at as i64).map(|t| t.to_zoned(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
        println!("{when}  {:<14} {:<18} {:<16} {}", v["person"].as_str().unwrap_or(""), v["device"].as_str().unwrap_or(""), v["action"].as_str().unwrap_or(""), v["target"].as_str().unwrap_or(""));
        n += 1;
    }
    if n == 0 { println!("Nothing recorded yet"); }
    Ok(())
}
/// (0.11.0) The owner's settings for the team.
fn team_cmd(a: &[&str]) -> Result<(), String> {
    use crate::core::remote::auth::HostCfg;
    let hdir = crate::core::remote::dir();
    if a.len() >= 3 {
        let (k, v) = (a[1], a[2]);
        let yes = |v: &str| matches!(v, "on" | "yes" | "true");
        let num = |v: &str| if matches!(v, "none" | "never" | "off" | "0") { Ok(0.0) } else { v.trim_start_matches('$').parse::<f64>().map_err(|_| format!("Not a number: {v}")) };
        let mut r = Ok(());
        let n = num(v);
        HostCfg::edit_in(&hdir, |c| r = match k {
            "cap" => n.clone().map(|x| c.team.cap_cents = (x * 100.0).round() as u64),
            "sessions" => n.clone().map(|x| c.team.max_sessions = x as u32),
            "idle" => n.clone().map(|x| c.team.idle_min = x as u32),
            "members-skip" => { c.team.members_skip = yes(v); Ok(()) }
            "members-update" => { c.team.members_update = yes(v); Ok(()) }
            "members-switches" => { c.team.members_switches = yes(v); Ok(()) }
            "members-everything" => { c.team.members_everything = yes(v); Ok(()) }
            _ => Err(format!("No setting {k} (cap, sessions, idle, members-skip, members-update, members-switches, members-everything)")),
        });
        r?;
        log(&format!("team: {k} {v}"));
    }
    let t = HostCfg::load_in(&hdir).team;
    let on = |b: bool| if b { "on" } else { "off" };
    println!("cap                 {}  (spending per person per month on the company key)", if t.cap_cents == 0 { "none".into() } else { format!("${:.2}", t.cap_cents as f64 / 100.0) });
    println!("sessions            {}  (running sessions per person)", if t.max_sessions == 0 { "no limit".into() } else { t.max_sessions.to_string() });
    println!("idle                {}  (stop sessions idle this many minutes)", if t.idle_min == 0 { "never".into() } else { format!("{} min", t.idle_min) });
    println!("members-skip        {}  (members may skip permissions)", on(t.members_skip));
    println!("members-update      {}  (members may update or restart the server)", on(t.members_update));
    println!("members-switches    {}  (members may change Docker Auto, Claude's browser, members' network)", on(t.members_switches));
    println!("members-everything  {}  (members may set an automation to Everything)", on(t.members_everything));
    Ok(())
}
