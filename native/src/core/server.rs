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
    Path::new(&std::env::var("HOME").unwrap_or_else(|_| "/".into())).join(".tern/server")
}
/// Its settings (server.json).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Cfg {
    /// the UDP port it listens on (devices reach it at host:port)
    #[serde(default = "default_port")] pub port: u16,
    /// n0's lookup and relays too (reachable by its ID alone, through firewalls that block UDP)
    #[serde(default = "yes")] pub relays: bool,
    /// answer Macs on the same network that look for its ID
    #[serde(default)] pub lan: bool,
    /// update itself when a new version is out and nothing is running
    #[serde(default)] pub auto_update: bool,
    /// its name as devices see it (default: the machine's host name)
    #[serde(default)] pub name: Option<String>,
}
fn default_port() -> u16 { DEFAULT_PORT }
fn yes() -> bool { true }
impl Default for Cfg { fn default() -> Self { Cfg { port: DEFAULT_PORT, relays: true, lan: false, auto_update: false, name: None } } }
pub fn load_cfg() -> Cfg { std::fs::read_to_string(dir().join("server.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default() }
fn save_cfg(c: &Cfg) -> Result<(), String> { std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?; std::fs::write(dir().join("server.json"), serde_json::to_string_pretty(c).unwrap_or_default()).map_err(|e| e.to_string()) }

fn now_ms() -> u64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0) }
fn stamp() -> String { std::process::Command::new("date").arg("+%Y-%m-%d %H:%M:%S").output().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default() }
/// A line in the server's log (server.log; the audit lines — who came in, who was refused — too).
pub fn log(line: &str) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(dir());
    let f = dir().join("server.log");
    // kept short: past 5 MB the older half goes
    if std::fs::metadata(&f).is_ok_and(|m| m.len() > 5 * 1024 * 1024) { if let Ok(t) = std::fs::read_to_string(&f) { let _ = std::fs::write(&f, &t[t.len() / 2..]); } }
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(&f) { let _ = writeln!(fh, "{} {line}", stamp()); }
    eprintln!("{line}");
}
fn pid_file() -> PathBuf { dir().join("server.pid") }
/// The pid of the running server, if one runs.
pub fn running_pid() -> Option<u32> {
    let pid: u32 = std::fs::read_to_string(pid_file()).ok()?.trim().parse().ok()?;
    alive(pid).then_some(pid)
}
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
    let r = match a.first().copied().unwrap_or("help") {
        "run" => run(),
        "pair" => pair(),
        "devices" => devices(),
        "remove" => remove(a.get(1).copied().unwrap_or("")),
        "status" => status(),
        "doctor" => doctor(),
        "logs" => { let t = std::fs::read_to_string(dir().join("server.log")).unwrap_or_default(); let lines: Vec<&str> = t.lines().collect(); println!("{}", lines[lines.len().saturating_sub(200)..].join("\n")); Ok(()) }
        "service" => crate::core::server_svc::service(a.get(1).copied().unwrap_or("status")),
        "update" => crate::core::server_svc::update(true),
        "port" => set_port(a.get(1).copied().unwrap_or("")),
        "relays" => set_relays(a.get(1).copied().unwrap_or("")),
        "id" => { println!("{}", crate::core::remote::my_id()); Ok(()) }
        "version" | "--version" | "-V" => { println!("Tern Server {}", crate::core::update::current()); Ok(()) }
        _ => { println!("{}", HELP); Ok(()) }
    };
    match r { Ok(()) => 0, Err(e) => { eprintln!("{e}"); 1 } }
}
const HELP: &str = "Tern Server: your projects, terminals and Claude Code on this machine, worked on from Tern on your laptop.

  tern-server pair                 let a device in: a one-time pairing string (and QR code), valid 10 minutes
  tern-server status               running or not, its ID and address, devices, Claude Code
  tern-server devices              the devices let in
  tern-server remove <name or ID>  take a device's access away (it is disconnected at once)
  tern-server doctor               what this machine has and lacks
  tern-server logs                 the last lines of its log
  tern-server service install      start with the machine (uninstall | status)
  tern-server update               the newest version, checked and swapped in
  tern-server port <number>        the UDP port it listens on (default 47490)
  tern-server relays on|off        n0's lookup and relays (reachable by ID alone, and through firewalls)
  tern-server run                  serve now, in this terminal (what the service runs)";

/// Serve until stopped.
fn run() -> Result<(), String> {
    if let Some(pid) = running_pid() { if pid != std::process::id() { return Err(format!("Tern Server runs already (pid {pid}). tern-server status tells more.")) } }
    let cfg = load_cfg();
    *crate::core::remote::SERVER_NET.lock().unwrap() = Some(crate::core::remote::ServerNet { port: cfg.port, relays: cfg.relays });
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
            HostEv::Ask { .. } | HostEv::AskEnded { .. } => {}
        }
    })?;
    std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
    std::fs::write(pid_file(), std::process::id().to_string()).map_err(|e| e.to_string())?;
    let addrs: Vec<String> = crate::core::remote::bound_addrs().iter().map(|a| a.to_string()).collect();
    log(&format!("Tern Server {} serving as \"{name}\" · ID {} · UDP {} ({}) · n0 relays {}", crate::core::update::current(), crate::core::remote::my_id(), cfg.port, addrs.join(", "), if cfg.relays { "on" } else { "off" }));
    let health = crate::core::claude_health::check();
    log(&format!("Claude Code: {}", health_words(&health)));
    // the device list follows `tern-server remove` (another process writes host.json)
    let hdir = crate::core::remote::dir();
    let mut seen = std::fs::metadata(hdir.join("host.json")).and_then(|m| m.modified()).ok();
    let mut last_update_look = now_ms();
    loop {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let now = std::fs::metadata(hdir.join("host.json")).and_then(|m| m.modified()).ok();
        if now != seen { seen = now; host.reload(); }
        // an update a device asked for, or auto-update once an hour: when no Claude turn runs here
        let asked = UPDATE_WANTED.load(std::sync::atomic::Ordering::Relaxed);
        if (asked || (load_cfg().auto_update && now_ms().saturating_sub(last_update_look) > 3600_000)) && !host.busy() {
            last_update_look = now_ms(); UPDATE_WANTED.store(false, std::sync::atomic::Ordering::Relaxed);
            if let Err(e) = crate::core::server_svc::update(false) { if asked { log(&format!("update: {e}")); } }
        }
        if !std::path::Path::new(&pid_file()).exists() { log("stopped (its pid file was removed)"); return Ok(()) }
    }
}
static UPDATE_WANTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
fn short(id: &str) -> String { id.chars().take(10).collect() }
pub fn health_words(h: &crate::core::claude_health::Health) -> String {
    use crate::core::claude_health::Health;
    match h { Health::Ok { version } => format!("{version}, signed in"), Health::Missing => format!("not installed: {}", crate::core::claude_health::INSTALL), Health::Old { version } => format!("{version} is too old: claude update"), Health::SignedOut { version } => format!("{version}, not signed in: run  claude  in a terminal here (from Tern: a terminal of this server) and sign in") }
}

/// A pairing string: the ID, a one-time code and where to reach it, for "Connect to a server…" in Tern.
fn pair() -> Result<(), String> {
    let cfg = load_cfg();
    let hdir = crate::core::remote::dir();
    let code = crate::core::remote::auth::new_pair_code(&hdir, now_ms());
    let id = crate::core::remote::my_id();
    let addr = public_addr(cfg.port);
    let s = pairing_string(&id, &code, addr.as_deref());
    println!("Pairing string (valid 10 minutes, for one device):\n\n  {s}\n");
    if let Some(q) = qr(&s) { println!("{q}"); }
    println!("In Tern on your laptop: the globe in the status bar → Connect to a server… → paste it (or type the ID and the code {code}).");
    if running_pid().is_none() { println!("\nTern Server is not running yet: tern-server service install (or tern-server run)."); }
    log("a pairing code was made");
    Ok(())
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
    for t in &c.trusted { println!("{:<28} {}  added {}  last seen {}", t.name, short(&t.id), ago(t.added_ms), if t.last_ms == 0 { "never".into() } else { ago(t.last_ms) }); }
    Ok(())
}
fn ago(ms: u64) -> String { let s = now_ms().saturating_sub(ms) / 1000; if s < 120 { "just now".into() } else if s < 7200 { format!("{} min ago", s / 60) } else if s < 172800 { format!("{} h ago", s / 3600) } else { format!("{} days ago", s / 86400) } }
fn remove(who: &str) -> Result<(), String> {
    if who.trim().is_empty() { return Err("tern-server remove <name or ID> (tern-server devices lists them)".into()) }
    let hdir = crate::core::remote::dir();
    let mut c = crate::core::remote::host_cfg();
    let before = c.trusted.len();
    let w = who.to_lowercase();
    c.trusted.retain(|t| !(t.id.starts_with(&w) || t.name.to_lowercase() == w));
    let n = before - c.trusted.len();
    if n == 0 { return Err(format!("No device \"{who}\" (tern-server devices lists them)")) }
    c.save_in(&hdir);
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
    Ok(())
}
fn set_port(p: &str) -> Result<(), String> { let n: u16 = p.parse().map_err(|_| "tern-server port <1024–65535>".to_string())?; if n < 1024 { return Err("Use a port of 1024 or more".into()) } let mut c = load_cfg(); c.port = n; save_cfg(&c)?; println!("Port {n} (UDP). Restart Tern Server to use it: tern-server service restart"); Ok(()) }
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
}
