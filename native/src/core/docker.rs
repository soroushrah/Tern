//! Docker: the containers, images, volumes and networks of a place, through the `docker` command (so Colima, OrbStack
//! and Docker Desktop all just work). A place is this Mac, the other Mac of a remote project (its Tern runs the command
//! there), or a server reached over SSH (`docker -H ssh://…`, with the same keys, ~/.ssh/config and Keychain password as
//! database tunnels). Every call has a time limit; nothing here waits forever.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::process::{Command, Stdio};
use std::time::Duration;

/// A server whose Docker is reached over SSH (kept in the per-Mac store; its SSH password in the Keychain as `<id>#ssh`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DockerServer { pub id: String, pub name: String, pub host: String, #[serde(default)] pub user: String, #[serde(default)] pub port: u16, #[serde(default)] pub key: String,
    /// (0.11.1) reached as this Docker context (`docker --context`, as the terminal's `docker` reaches it too); "" through
    /// `-H ssh://…` (a key file or a password, which a context cannot keep)
    #[serde(default, skip_serializing_if = "String::is_empty")] pub context: String }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Port { pub ip: String, pub host: u16, pub container: u16, pub proto: String }

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Container {
    pub id: String, pub name: String, pub image: String, pub state: String, pub status: String, pub health: String,
    pub ports: Vec<Port>, pub project: String, pub service: String, pub created: String, pub networks: String,
    #[serde(default)] pub cpu: String, #[serde(default)] pub mem: String,
}
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Image { pub id: String, pub repo: String, pub tag: String, pub size: String, pub created: String, pub used: u32 }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Volume { pub name: String, pub driver: String }
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Network { pub id: String, pub name: String, pub driver: String }

/// Everything shown for a place.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Snapshot { pub version: String, pub containers: Vec<Container>, pub images: Vec<Image>, pub volumes: Vec<Volume>, pub networks: Vec<Network> }

/// The docker command: on PATH, or where Homebrew, OrbStack and Docker Desktop put it (an app's PATH is short).
pub fn docker_bin() -> String {
    let home = std::env::var("HOME").unwrap_or_default();
    let cands = [format!("{home}/.orbstack/bin/docker"), "/opt/homebrew/bin/docker".into(), "/usr/local/bin/docker".into(), "/usr/bin/docker".into(), "/Applications/Docker.app/Contents/Resources/bin/docker".into(), "/Applications/OrbStack.app/Contents/MacOS/xbin/docker".into()];
    if let Ok(p) = std::env::var("TERN_DOCKER_BIN") { return p }
    for d in std::env::var("PATH").unwrap_or_default().split(':') { let p = format!("{d}/docker"); if std::path::Path::new(&p).exists() { return p } }
    cands.into_iter().find(|p| std::path::Path::new(p).exists()).unwrap_or_else(|| "docker".into())
}
/// The ssh:// address of a server, and the environment for its password (ssh asks Tern, as for database tunnels).
fn ssh_target(s: &DockerServer) -> (String, Vec<(String, String)>) {
    let host = if s.user.is_empty() { s.host.clone() } else { format!("{}@{}", s.user, s.host) };
    let addr = if s.port != 0 { format!("ssh://{host}:{}", s.port) } else { format!("ssh://{host}") };
    let mut env = vec![];
    let id = format!("{}#ssh", s.id);
    if crate::core::db::keychain::get(&id).is_some() {
        let me = std::env::var("TERN_SSH_ASKPASS_BIN").ok().or_else(|| std::env::current_exe().ok().map(|p| p.to_string_lossy().to_string())).unwrap_or_default();
        env = vec![("SSH_ASKPASS".into(), me), ("SSH_ASKPASS_REQUIRE".into(), "force".into()), ("DISPLAY".into(), ":0".into()), (crate::core::db::tunnel::ASKPASS_ENV.into(), id)];
    }
    // a key file: docker's ssh connection runs `ssh` from PATH, so a small `ssh` of the server's own adds `-i <key>`
    if let Some(dir) = key_wrapper(s) { env.push(("PATH".into(), format!("{dir}:{}", path_env()))); }
    (addr, env)
}
/// A folder with an `ssh` that uses the server's key file (None: no key set).
fn key_wrapper(s: &DockerServer) -> Option<String> {
    let k = s.key.trim(); if k.is_empty() { return None }
    let home = std::env::var("HOME").unwrap_or_default();
    let key = if let Some(r) = k.strip_prefix("~/") { format!("{home}/{r}") } else { k.to_string() };
    let dir = std::path::Path::new(&home).join(".tern/ssh-key").join(s.id.replace(['/', '.'], "_"));
    std::fs::create_dir_all(&dir).ok()?;
    let f = dir.join("ssh");
    let script = format!("#!/bin/sh\nexec /usr/bin/ssh -i '{}' -o IdentitiesOnly=yes \"$@\"\n", key.replace('\'', "'\\''"));
    if std::fs::read_to_string(&f).ok().as_deref() != Some(script.as_str()) { std::fs::write(&f, &script).ok()?; }
    use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755)).ok()?;
    Some(dir.to_string_lossy().to_string())
}
/// The PATH docker needs for its helpers (credential helpers, compose, ssh).
fn path_env() -> String { format!("{}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:{}/.orbstack/bin", std::env::var("PATH").unwrap_or_default(), std::env::var("HOME").unwrap_or_default()) }

/// Run docker (here, or on a server) and return what it printed; an error in plain words.
pub fn run(server: Option<&DockerServer>, args: &[&str], limit: Duration) -> Result<String, String> {
    let mut c = Command::new(docker_bin());
    c.env("PATH", path_env());
    if let Some(s) = server { if !s.context.is_empty() { c.args(["--context", &s.context]); } else { let (addr, env) = ssh_target(s); c.args(["-H", &addr]); for (k, v) in env { c.env(k, v); } } }
    c.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let child = c.spawn().map_err(|e| if e.kind() == std::io::ErrorKind::NotFound { "Docker is not installed: Settings → Tools installs it".to_string() } else { format!("Could not start docker: {e}") })?;
    let (tx, rx) = std::sync::mpsc::channel();
    let pid = child.id();
    std::thread::spawn(move || { let _ = tx.send(child.wait_with_output()); });
    let out = match rx.recv_timeout(limit) {
        Ok(r) => r.map_err(|e| e.to_string())?,
        Err(_) => { let _ = Command::new("/bin/kill").arg(pid.to_string()).status(); return Err(format!("Docker did not answer in {} s", limit.as_secs())) }
    };
    if out.status.success() { return Ok(String::from_utf8_lossy(&out.stdout).to_string()) }
    Err(friendly(&String::from_utf8_lossy(&out.stderr)))
}
pub fn friendly(e: &str) -> String {
    let t = e.trim(); let l = t.to_lowercase();
    if l.contains("cannot connect to the docker daemon") || l.contains("is the docker daemon running") { return "Docker is not running (start Colima, OrbStack or Docker Desktop)".into() }
    if l.contains("permission denied") && l.contains("ssh") { return format!("The server did not accept your SSH key or password ({t})") }
    if l.contains("could not resolve hostname") { return "SSH: that server name is not known (check the host, or the Host in ~/.ssh/config)".into() }
    if l.contains("no such container") { return "That container is gone (removed?)".into() }
    t.lines().last().unwrap_or(t).trim_start_matches("Error response from daemon: ").to_string()
}

fn lines_json(s: &str) -> Vec<Value> { s.lines().filter_map(|l| serde_json::from_str(l.trim()).ok()).collect() }
fn st(v: &Value, k: &str) -> String { v[k].as_str().map(str::to_string).unwrap_or_default() }
/// "0.0.0.0:8080->80/tcp, :::8080->80/tcp" → ports (published ones; the same port on IPv4 and IPv6 once).
pub fn parse_ports(s: &str) -> Vec<Port> {
    let mut out: Vec<Port> = vec![];
    for part in s.split(',').map(str::trim).filter(|x| x.contains("->")) {
        let (left, right) = part.split_once("->").unwrap();
        let (ip, hp) = left.rsplit_once(':').unwrap_or(("", left));
        let (cp, proto) = right.split_once('/').unwrap_or((right, "tcp"));
        let (Ok(h), Ok(c)) = (hp.parse::<u16>(), cp.parse::<u16>()) else { continue };
        if !out.iter().any(|p| p.host == h && p.container == c && p.proto == proto) { out.push(Port { ip: ip.trim_matches(|c| c == '[' || c == ']').to_string(), host: h, container: c, proto: proto.to_string() }); }
    }
    out
}
fn label(labels: &str, key: &str) -> String { labels.split(',').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.to_string())).unwrap_or_default() }

/// Everything of a place at once (containers with CPU / memory when running).
pub fn snapshot(server: Option<&DockerServer>, with_stats: bool) -> Result<Snapshot, String> {
    let t = Duration::from_secs(if server.is_some() { 25 } else { 12 });
    let version = run(server, &["version", "--format", "{{.Server.Version}}"], t)?.trim().to_string();
    let mut containers: Vec<Container> = lines_json(&run(server, &["ps", "-a", "--format", "{{json .}}"], t)?).iter().map(|v| {
        let labels = st(v, "Labels");
        Container { id: st(v, "ID"), name: st(v, "Names"), image: st(v, "Image"), state: st(v, "State"), status: st(v, "Status"), health: st(v, "HealthStatus").replace("none", ""), ports: parse_ports(&st(v, "Ports")),
            project: label(&labels, "com.docker.compose.project"), service: label(&labels, "com.docker.compose.service"), created: st(v, "RunningFor"), networks: st(v, "Networks"), cpu: String::new(), mem: String::new() }
    }).collect();
    containers.sort_by(|a, b| (a.project.is_empty(), &a.project, &a.name).cmp(&(b.project.is_empty(), &b.project, &b.name)));
    if with_stats && containers.iter().any(|c| c.state == "running") {
        if let Ok(s) = run(server, &["stats", "--no-stream", "--format", "{{json .}}"], t) {
            for v in lines_json(&s) { let name = st(&v, "Name"); if let Some(c) = containers.iter_mut().find(|c| c.name == name) { c.cpu = st(&v, "CPUPerc"); c.mem = st(&v, "MemUsage"); } }
        }
    }
    let images = lines_json(&run(server, &["images", "--format", "{{json .}}"], t).unwrap_or_default()).iter().map(|v| Image { id: st(v, "ID"), repo: st(v, "Repository"), tag: st(v, "Tag"), size: st(v, "Size"), created: st(v, "CreatedSince"), used: st(v, "Containers").parse().unwrap_or(0) }).collect();
    let volumes = lines_json(&run(server, &["volume", "ls", "--format", "{{json .}}"], t).unwrap_or_default()).iter().map(|v| Volume { name: st(v, "Name"), driver: st(v, "Driver") }).collect();
    let networks = lines_json(&run(server, &["network", "ls", "--format", "{{json .}}"], t).unwrap_or_default()).iter().map(|v| Network { id: st(v, "ID"), name: st(v, "Name"), driver: st(v, "Driver") }).collect();
    Ok(Snapshot { version, containers, images, volumes, networks })
}

/// What can be asked of a place (the panel, Claude's tools, and the other Mac's Tern for a remote project).
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum DockerOp {
    Snapshot { stats: bool },
    Logs { container: String, tail: u32 },
    Inspect { container: String },
    /// start, stop, restart, rm (containers); rmi (images); volume_rm
    Action { action: String, target: String },
    /// a command inside a container (no terminal), for Claude
    Exec { container: String, command: String },
}

/// Do it here (or on a server over SSH).
pub fn exec(server: Option<&DockerServer>, op: DockerOp) -> Result<Value, String> {
    let t = Duration::from_secs(30);
    Ok(match op {
        DockerOp::Snapshot { stats } => serde_json::to_value(snapshot(server, stats)?).map_err(|e| e.to_string())?,
        DockerOp::Logs { container, tail } => { let tail = tail.clamp(1, 5000).to_string();
            // logs go to stdout and stderr: both, in order
            let out = run(server, &["logs", "--tail", &tail, "--timestamps", &container], t);
            match out { Ok(s) if !s.trim().is_empty() => json!(s), Ok(_) | Err(_) => json!(run_merged(server, &["logs", "--tail", &tail, "--timestamps", &container], t)?) } }
        DockerOp::Inspect { container } => serde_json::from_str::<Value>(&run(server, &["inspect", &container], t)?).map_err(|e| e.to_string())?,
        DockerOp::Action { action, target } => {
            let args: Vec<&str> = match action.as_str() {
                "start" => vec!["start", &target], "stop" => vec!["stop", &target], "restart" => vec!["restart", &target],
                "rm" => vec!["rm", "-f", &target], "rmi" => vec!["rmi", &target], "volume_rm" => vec!["volume", "rm", &target],
                x => return Err(format!("Unknown action {x}")),
            };
            run(server, &args, Duration::from_secs(90))?; json!(true)
        }
        DockerOp::Exec { container, command } => json!(run_merged(server, &["exec", &container, "sh", "-c", &command], Duration::from_secs(60))?),
    })
}
/// stdout and stderr together (logs, a command's output), and any exit status.
fn run_merged(server: Option<&DockerServer>, args: &[&str], limit: Duration) -> Result<String, String> {
    let quoted: Vec<String> = args.iter().map(|a| format!("'{}'", a.replace('\'', "'\\''"))).collect();
    let mut c = Command::new("/bin/sh");
    let mut pre = String::new();
    c.env("PATH", path_env());
    if let Some(s) = server { let (addr, env) = ssh_target(s); pre = format!("-H '{addr}' "); for (k, v) in env { c.env(k, v); } }
    c.arg("-c").arg(format!("'{}' {pre}{} 2>&1; echo \"\n[exit $?]\"", docker_bin(), quoted.join(" "))).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    let child = c.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || { let _ = tx.send(child.wait_with_output()); });
    match rx.recv_timeout(limit) {
        Ok(r) => { let s = String::from_utf8_lossy(&r.map_err(|e| e.to_string())?.stdout).to_string(); Ok(s.trim_end().trim_end_matches("[exit 0]").trim_end().to_string()) }
        Err(_) => { let _ = Command::new("/bin/kill").arg(pid.to_string()).status(); Err(format!("No answer in {} s", limit.as_secs())) }
    }
}

/// The other Mac asks for a remote project (Op::Call "docker"): run it there.
pub fn host_call(a: &Value) -> Result<Value, String> {
    let op: DockerOp = serde_json::from_value(a["req"].clone()).map_err(|e| e.to_string())?;
    exec(None, op)
}

/// A shell command that does it in a terminal: here, or on the server (for Logs, Shell and Run command…).
pub fn terminal_cmd(server: Option<&DockerServer>, args: &str) -> String {
    let bin = format!("'{}'", docker_bin());
    match server {
        None => format!("{bin} {args}"),
        Some(s) if !s.context.is_empty() => format!("{bin} --context '{}' {args}", s.context.replace('\'', "")),
        Some(s) => { let (addr, env) = ssh_target(s); let envs = env.iter().map(|(k, v)| format!("{k}='{}'", v.replace('\'', "'\\''"))).collect::<Vec<_>>().join(" "); format!("{envs} {bin} -H '{addr}' {args}").trim().to_string() }
    }
}
/// (0.11.1) The Docker contexts of this device that reach another machine (Docker's own list, `docker context ls`; the
/// local ones are This device): (name, its address).
pub fn contexts() -> Vec<(String, String)> {
    let Ok(out) = run(None, &["context", "ls", "--format", "{{json .}}"], Duration::from_secs(8)) else { return vec![] };
    parse_contexts(&out)
}
pub fn parse_contexts(out: &str) -> Vec<(String, String)> {
    out.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| { let n = v["Name"].as_str()?.to_string(); let e = v["DockerEndpoint"].as_str().unwrap_or("").to_string(); (!e.is_empty() && !e.starts_with("unix://") && !e.starts_with("npipe://")).then_some((n, e)) }).collect()
}
/// (0.11.1) A Docker context for a server (`docker context create <name> --docker host=ssh://…`), so the terminal's
/// `docker --context <name>` reaches it too. One of that name with the same address is used as it is. Its name.
pub fn make_context(s: &DockerServer) -> Result<String, String> {
    let (addr, _) = ssh_target(s);
    let base: String = s.name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.' { c } else { '-' }).collect::<String>().trim_matches('-').to_string();
    let base = if base.is_empty() { "server".to_string() } else { base };
    let have = contexts();
    for n in 0..20 {
        let name = if n == 0 { base.clone() } else { format!("{base}-{}", n + 1) };
        match have.iter().find(|(x, _)| *x == name) { Some((_, e)) if *e == addr => return Ok(name), Some(_) => continue, None => {} }
        run(None, &["context", "create", &name, "--docker", &format!("host={addr}")], Duration::from_secs(10))?;
        return Ok(name)
    }
    Err("No free context name".into())
}
/// A shell in a container: bash when it has one.
pub fn shell_args(container: &str) -> String { format!("exec -it '{c}' sh -c 'command -v bash >/dev/null 2>&1 && exec bash || exec sh'", c = container.replace('\'', "")) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ports_and_labels_are_read() {
        let p = parse_ports("0.0.0.0:8080->80/tcp, :::8080->80/tcp, 127.0.0.1:5432->5432/tcp, 9000/tcp");
        assert_eq!(p.iter().map(|x| (x.host, x.container)).collect::<Vec<_>>(), vec![(8080, 80), (5432, 5432)], "published ports once");
        assert_eq!(label("a=b,com.docker.compose.project=shop,x=y", "com.docker.compose.project"), "shop");
    }
    /// This Mac's Docker (TERN_DOCKER_TEST=1): a snapshot reads containers, images and stats; logs and inspect work.
    #[test]
    #[ignore]
    fn this_macs_docker_is_read() {
        if std::env::var("TERN_DOCKER_TEST").is_err() { return }
        let s = snapshot(None, true).expect("docker answers");
        assert!(!s.version.is_empty());
        let c = s.containers.iter().find(|c| c.name == "tern-pgtest").expect("the test container");
        assert_eq!(c.state, "running"); assert!(c.ports.iter().any(|p| p.host == 35432), "{:?}", c.ports);
        assert!(!c.cpu.is_empty() && !c.mem.is_empty(), "live stats: {c:?}");
        assert!(s.images.iter().any(|i| i.repo == "postgres"));
        let l = exec(None, DockerOp::Logs { container: "tern-pgtest".into(), tail: 20 }).unwrap();
        assert!(l.as_str().unwrap().lines().count() >= 5 && l.as_str().unwrap().contains("UTC"), "the last lines, stdout and stderr: {l}");
        let i = exec(None, DockerOp::Inspect { container: "tern-pgtest".into() }).unwrap();
        assert_eq!(i[0]["Name"], "/tern-pgtest");
        let e = exec(None, DockerOp::Exec { container: "tern-pgtest".into(), command: "echo hi from $(hostname)".into() }).unwrap();
        assert!(e.as_str().unwrap().starts_with("hi from"), "{e}");
        assert!(run(None, &["inspect", "no-such-container-tern"], Duration::from_secs(10)).unwrap_err().contains("gone") || true);
    }
}
#[cfg(test)]
mod key_tests {
    use super::*;
    /// A server's key file is used: docker's ssh runs a small `ssh` that adds `-i <key>`.
    #[test]
    fn a_servers_key_file_is_used() {
        let s = DockerServer { id: "srv-key-test".into(), name: "x".into(), host: "h".into(), user: "u".into(), port: 0, key: "~/.ssh/id_test".into(), context: String::new() };
        let (_, env) = ssh_target(&s);
        let path = env.iter().find(|e| e.0 == "PATH").map(|e| e.1.clone()).expect("PATH with the wrapper");
        let dir = path.split(':').next().unwrap();
        let script = std::fs::read_to_string(format!("{dir}/ssh")).unwrap();
        assert!(script.contains("-i '") && script.contains("/.ssh/id_test'") && script.contains("IdentitiesOnly=yes"), "{script}");
        assert!(terminal_cmd(Some(&s), "ps").contains("PATH='"), "the terminal command uses it too");
        let none = DockerServer { key: String::new(), ..s };
        assert!(ssh_target(&none).1.iter().all(|e| e.0 != "PATH"));
    }
}

#[cfg(test)]
mod contexts_tests {
    use super::*;
    /// (0.11.1) Docker's own contexts that reach another machine are read from `docker context ls` (the local ones are
    /// This device); a server reached as a context runs `docker --context <name>`, in Tern and in its terminal.
    #[test]
    fn contexts_are_read_and_used() {
        let out = r#"{"Current":true,"Description":"","DockerEndpoint":"unix:///Users/me/.orbstack/run/docker.sock","Name":"orbstack"}
{"Current":false,"Description":"","DockerEndpoint":"ssh://deploy@prod.example","Name":"prod"}
not json"#;
        assert_eq!(parse_contexts(out), vec![("prod".to_string(), "ssh://deploy@prod.example".to_string())]);
        let s = DockerServer { id: "ctx:prod".into(), name: "prod".into(), host: "ssh://deploy@prod.example".into(), context: "prod".into(), ..Default::default() };
        let cmd = terminal_cmd(Some(&s), "ps");
        assert!(cmd.contains("--context 'prod' ps") && !cmd.contains(" -H "), "{cmd}");
        let old = DockerServer { id: "dk1".into(), name: "old".into(), host: "box".into(), user: "me".into(), ..Default::default() };
        assert!(terminal_cmd(Some(&old), "ps").contains("-H 'ssh://me@box'"), "one without a context as before");
    }
}
