//! SSH tunnels for databases behind a server: the Mac's own `ssh` (so ~/.ssh/config, keys, jump hosts, ProxyJump and
//! the ssh-agent / 1Password agent all just work), forwarding a free local port to the database as the server sees it.
use std::io::Read;
use std::net::TcpStream;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Ssh {
    /// a host from ~/.ssh/config, or a host name / address
    pub host: String,
    #[serde(default)] pub user: String,
    #[serde(default)] pub port: u16,
    /// a key file (empty: ssh's own choice: config, agent, default keys)
    #[serde(default)] pub key: String,
}

/// A running tunnel: 127.0.0.1:`port` reaches the database; it closes when dropped.
pub struct Tunnel { pub port: u16, child: Child }
impl Drop for Tunnel { fn drop(&mut self) { let _ = self.child.kill(); let _ = self.child.wait(); } }
impl Tunnel { pub fn alive(&mut self) -> bool { matches!(self.child.try_wait(), Ok(None)) } }

fn free_port() -> std::io::Result<u16> { Ok(std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port()) }

/// The ssh command line for a tunnel (no password prompts: keys, agent or config).
pub fn args(s: &Ssh, local: u16, db_host: &str, db_port: u16, password: bool) -> Vec<String> { args_via(s, local, db_host, db_port, password, None) }
/// (0.10.0) `via`: SSH itself goes through one of your machines (Tern's proxy for it on 127.0.0.1, and Tern as ssh's
/// ProxyCommand: the standard jump-host way; the SSH key or password stay on this computer, the machine only carries
/// the encrypted bytes).
pub fn args_via(s: &Ssh, local: u16, db_host: &str, db_port: u16, password: bool, via: Option<(&str, u16)>) -> Vec<String> {
    let mut a: Vec<String> = vec!["-N".into(), "-L".into(), format!("127.0.0.1:{local}:{db_host}:{db_port}")];
    if let Some((exe, port)) = via { a.push("-o".into()); a.push(format!("ProxyCommand='{}' {CONNECT_FLAG} 127.0.0.1:{port} %h %p", exe.replace('\'', "'\\''"))); }
    for o in ["ExitOnForwardFailure=yes", "ServerAliveInterval=15", "ServerAliveCountMax=3", "StrictHostKeyChecking=accept-new", "ConnectTimeout=15"] { a.push("-o".into()); a.push(o.into()); }
    // no prompts without a saved password; with one, ssh asks Tern (SSH_ASKPASS) once
    if password { a.extend(["-o".into(), "NumberOfPasswordPrompts=1".into()]); } else { a.extend(["-o".into(), "BatchMode=yes".into()]); }
    // tests: their own known_hosts (never yours)
    if let Ok(k) = std::env::var("TERN_SSH_KNOWN_HOSTS") { a.extend(["-o".into(), format!("UserKnownHostsFile={k}")]); }
    if s.port != 0 { a.push("-p".into()); a.push(s.port.to_string()); }
    if !s.key.is_empty() { a.push("-i".into()); a.push(shellexpand(&s.key)); a.push("-o".into()); a.push("IdentitiesOnly=yes".into()); }
    a.push(if s.user.is_empty() { s.host.clone() } else { format!("{}@{}", s.user, s.host) });
    a
}
fn shellexpand(p: &str) -> String { match p.strip_prefix("~/") { Some(r) => format!("{}/{r}", std::env::var("HOME").unwrap_or_default()), None => p.to_string() } }

/// What went wrong, in words a person can act on.
pub fn explain(stderr: &str) -> String {
    let e = stderr.trim();
    let l = e.to_lowercase();
    if l.contains("permission denied") { return format!("The server did not accept your SSH key or password ({}). Check the user, the password, or the key (or add it to your ssh-agent).", e.lines().last().unwrap_or(e)) }
    if l.contains("could not resolve hostname") { return "SSH: that server name is not known (check the host, or the Host in ~/.ssh/config).".into() }
    if l.contains("connection refused") { return "SSH: the server refused the connection (is SSH running there, on that port?).".into() }
    if l.contains("timed out") || l.contains("operation timed out") { return "SSH: the server did not answer (network, VPN or firewall?).".into() }
    if l.contains("administratively prohibited") || l.contains("forwarding") { return "SSH: the server does not allow forwarding to the database (AllowTcpForwarding).".into() }
    if l.contains("host key verification failed") || l.contains("remote host identification has changed") { return "SSH: the server's key changed since last time (see ~/.ssh/known_hosts). Tern does not connect to a server that may not be the same.".into() }
    if e.is_empty() { "SSH stopped without saying why".into() } else { format!("SSH: {e}") }
}

/// Open a tunnel and wait until the database is reachable through it.
/// `askpass`: the Keychain entry with the SSH password / key passphrase; ssh asks Tern for it (never on a command line).
pub fn open(s: &Ssh, db_host: &str, db_port: u16, askpass: Option<&str>) -> Result<Tunnel, String> { open_via(s, db_host, db_port, askpass, None) }
/// `via`: the port of Tern's proxy for a machine the SSH connection goes through.
pub fn open_via(s: &Ssh, db_host: &str, db_port: u16, askpass: Option<&str>, via: Option<u16>) -> Result<Tunnel, String> {
    let port = free_port().map_err(|e| e.to_string())?;
    let mut cmd = Command::new("/usr/bin/ssh");
    let me = std::env::var("TERN_SSH_ASKPASS_BIN").map(std::path::PathBuf::from).or_else(|_| std::env::current_exe()).map_err(|e| e.to_string())?.to_string_lossy().to_string();
    cmd.args(args_via(s, port, db_host, db_port, askpass.is_some(), via.map(|p| (me.as_str(), p)))).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
    if let Some(id) = askpass {
        // Tern itself answers (tests: the built app, not the test program)
        cmd.env("SSH_ASKPASS", &me).env("SSH_ASKPASS_REQUIRE", "force").env("DISPLAY", ":0").env(ASKPASS_ENV, id);
    }
    let mut child = crate::core::fsx::spawn(&mut cmd).map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "ssh is not installed on this computer: Settings → Tools installs it (or, when that server runs Tern, open the project there: no SSH needed)".to_string() } else { format!("Could not start ssh: {e}") })?;
    let t0 = Instant::now();
    loop {
        if let Ok(Some(_)) = child.try_wait() { let mut err = String::new(); if let Some(mut e) = child.stderr.take() { let _ = e.read_to_string(&mut err); } return Err(explain(&err)) }
        if TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), Duration::from_millis(200)).is_ok() { return Ok(Tunnel { port, child }) }
        if t0.elapsed() > Duration::from_secs(20) { let _ = child.kill(); return Err("SSH: the tunnel did not open in 20 s".into()) }
        std::thread::sleep(Duration::from_millis(150));
    }
}

/// (0.10.0) Tern as ssh's ProxyCommand: `tern --tern-connect 127.0.0.1:PORT host port` asks the machine's proxy for
/// host:port (HTTP CONNECT) and passes the bytes between ssh (stdin/stdout) and it.
pub const CONNECT_FLAG: &str = "--tern-connect";
pub fn connect_main(args: &[String]) -> i32 {
    let (Some(proxy), Some(host), Some(port)) = (args.first(), args.get(1), args.get(2)) else { eprintln!("usage: {CONNECT_FLAG} 127.0.0.1:PORT host port"); return 2 };
    match connect_pipe(proxy, host, port, std::io::stdin(), std::io::stdout()) { Ok(()) => 0, Err(e) => { eprintln!("Tern: {e}"); 1 } }
}
/// Through the proxy at `proxy` to host:port, then `input` → there and there → `output` until either side ends.
pub fn connect_pipe(proxy: &str, host: &str, port: &str, mut input: impl Read + Send + 'static, mut output: impl std::io::Write) -> Result<(), String> {
    use std::io::Write;
    let mut sock = TcpStream::connect(proxy).map_err(|e| format!("the machine's connection is not running here ({e}): is the machine connected in Tern?"))?;
    write!(sock, "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n").map_err(|e| e.to_string())?;
    // the answer's head, byte by byte (nothing of the SSH stream after it is read here)
    let mut head = Vec::new(); let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") { if sock.read(&mut b).map_err(|e| e.to_string())? == 0 { return Err("the machine closed the connection".into()) } head.push(b[0]); if head.len() > 8192 { return Err("the machine's answer is too long".into()) } }
    let first = String::from_utf8_lossy(&head).lines().next().unwrap_or("").to_string();
    if !first.split_whitespace().nth(1).is_some_and(|c| c == "200") { return Err(format!("the machine could not reach {host}:{port} ({first})")) }
    let mut up = sock.try_clone().map_err(|e| e.to_string())?;
    std::thread::spawn(move || { let _ = std::io::copy(&mut input, &mut up); let _ = up.shutdown(std::net::Shutdown::Write); });
    std::io::copy(&mut sock, &mut output).map_err(|e| e.to_string())?;
    let _ = output.flush();
    Ok(())
}

/// Set for ssh when Tern answers its password question: the Keychain entry to answer from.
pub const ASKPASS_ENV: &str = "TERN_SSH_ASKPASS_ID";
/// Tern started by ssh as its SSH_ASKPASS: print the password for a password or passphrase question, nothing else.
pub fn askpass_main() -> i32 {
    let Ok(id) = std::env::var(ASKPASS_ENV) else { return 1 };
    let prompt = std::env::args().nth(1).unwrap_or_default().to_lowercase();
    if !(prompt.contains("password") || prompt.contains("passphrase")) { return 1 }
    match super::keychain::get(&id) { Some(p) => { println!("{p}"); 0 } None => 1 }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// (0.10.0) SSH through a machine: Tern is ssh's ProxyCommand, with the machine's proxy port; the key stays here.
    #[test]
    fn ssh_through_a_machine_uses_tern_as_its_proxy_command() {
        let s = Ssh { host: "bastion.example.com".into(), user: "me".into(), ..Default::default() };
        let a = args_via(&s, 5555, "db.internal", 3306, false, Some(("/Applications/Tern's.app/tern", 6001)));
        let pc = a.iter().find(|x| x.starts_with("ProxyCommand=")).expect("a ProxyCommand");
        assert_eq!(pc, "ProxyCommand='/Applications/Tern'\\''s.app/tern' --tern-connect 127.0.0.1:6001 %h %p");
        assert!(a.last().unwrap() == "me@bastion.example.com" && !args(&s, 5555, "db.internal", 3306, false).iter().any(|x| x.starts_with("ProxyCommand")));
    }
    /// The ProxyCommand side: CONNECT through the machine's proxy, then bytes both ways; a refusal said in words.
    #[test]
    fn the_proxy_command_passes_bytes_through_the_machine() {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap(); let port = l.local_addr().unwrap().port();
        std::thread::spawn(move || { for (k, c) in l.incoming().enumerate() { let Ok(mut c) = c else { continue };
            let mut r = BufReader::new(c.try_clone().unwrap()); let mut first = String::new(); r.read_line(&mut first).unwrap();
            loop { let mut l2 = String::new(); r.read_line(&mut l2).unwrap(); if l2 == "\r\n" { break } }
            if k == 0 { assert!(first.starts_with("CONNECT bastion:22 ")); c.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
                let mut got = String::new(); r.read_line(&mut got).unwrap(); c.write_all(format!("echo:{got}").as_bytes()).unwrap(); }
            else { c.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").unwrap(); } } });
        let mut out = Vec::new();
        connect_pipe(&format!("127.0.0.1:{port}"), "bastion", "22", std::io::Cursor::new(b"SSH-2.0-x\n".to_vec()), &mut out).unwrap();
        assert_eq!(String::from_utf8_lossy(&out), "echo:SSH-2.0-x\n");
        let e = connect_pipe(&format!("127.0.0.1:{port}"), "bastion", "22", std::io::Cursor::new(vec![]), Vec::new()).unwrap_err();
        assert!(e.contains("could not reach bastion:22") && e.contains("403"), "{e}");
    }
}
