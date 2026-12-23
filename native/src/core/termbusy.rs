//! (0.18.1) What still runs in a terminal's shell: closing its tab asks first when something does. Looked at once, when
//! a tab is closed, on the machine the terminal is on (another machine answers `term_running`), never while drawing.
//!
//! A shell waiting for a command is idle, also one started inside another (`bash` typed in zsh). What the prompt keeps
//! beside itself (gitstatusd, starship) is not something that runs. Everything else is: a program in front, one in the
//! background (`npm start &`), an ssh session, a script.
use std::collections::HashMap;

/// A process: its number, who started it, and its command line.
#[derive(Clone, Debug, PartialEq)]
pub struct Proc { pub pid: u32, pub parent: u32, pub cmd: String }

fn word(cmd: &str) -> &str { cmd.split_whitespace().next().unwrap_or("") }
fn base(cmd: &str) -> &str { word(cmd).rsplit('/').next().unwrap_or("").trim_start_matches('-') }
/// A shell with nothing to do but wait: no script, no `-c`.
fn waiting_shell(cmd: &str) -> bool {
    ["sh", "bash", "zsh", "fish", "dash", "ksh", "tcsh", "csh", "nu", "pwsh"].contains(&base(cmd))
        && cmd.split_whitespace().skip(1).all(|a| ["-i", "-l", "-il", "-li", "--login", "--interactive"].contains(&a))
}
fn prompt_helper(cmd: &str) -> bool { let b = base(cmd); b.starts_with("gitstatusd") || b == "starship" || b == "oh-my-posh" }

/// The programs that run under shell `pid`, as they were typed ("npm run dev"): the first of each branch.
pub fn under(all: &[Proc], pid: u32) -> Vec<String> {
    let mut kids: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for p in all { if p.pid != p.parent { kids.entry(p.parent).or_default().push(p); } }
    let (mut out, mut todo, mut seen) = (vec![], vec![pid], std::collections::HashSet::new());
    while let Some(at) = todo.pop() {
        if !seen.insert(at) { continue }
        for k in kids.get(&at).into_iter().flatten() {
            if prompt_helper(&k.cmd) { continue }
            if waiting_shell(&k.cmd) { todo.push(k.pid); continue }
            out.push(shown(&k.cmd));
        }
    }
    out
}
/// A command line as a person knows it: the program without its folder, not too long.
pub fn shown(cmd: &str) -> String {
    let rest = cmd.trim_start().strip_prefix(word(cmd)).unwrap_or("").trim();
    let s = if rest.is_empty() { base(cmd).to_string() } else { format!("{} {rest}", base(cmd)) };
    if s.chars().count() > 60 { format!("{}…", s.chars().take(59).collect::<String>()) } else { s }
}

/// Every process of this machine (not those that ended and wait to be collected).
#[cfg(target_os = "linux")]
fn all() -> Vec<Proc> {
    let Ok(d) = std::fs::read_dir("/proc") else { return vec![] };
    d.flatten().filter_map(|e| {
        let pid: u32 = e.file_name().to_str()?.parse().ok()?;
        // "pid (name) state parent …": the name may hold spaces and brackets
        let st = std::fs::read_to_string(e.path().join("stat")).ok()?;
        let (head, tail) = st.rsplit_once(')')?;
        let mut f = tail.split_whitespace();
        if f.next()? == "Z" { return None }
        let parent = f.next()?.parse().ok()?;
        let args = std::fs::read(e.path().join("cmdline")).unwrap_or_default();
        let cmd = String::from_utf8_lossy(&args).split('\0').collect::<Vec<_>>().join(" ").trim().to_string();
        Some(Proc { pid, parent, cmd: if cmd.is_empty() { head.split_once('(').map(|x| x.1.to_string()).unwrap_or_default() } else { cmd } })
    }).collect()
}
#[cfg(not(target_os = "linux"))]
fn all() -> Vec<Proc> {
    let Ok(o) = std::process::Command::new("/bin/ps").args(["-axo", "pid=,ppid=,stat=,args="]).output() else { return vec![] };
    String::from_utf8_lossy(&o.stdout).lines().filter_map(line).collect()
}
#[cfg(any(test, not(target_os = "linux")))]
fn line(l: &str) -> Option<Proc> {
    let mut rest = l.trim_start();
    let mut next = || { let (a, b) = rest.split_once(char::is_whitespace)?; rest = b.trim_start(); Some(a.to_string()) };
    let (pid, parent, stat) = (next()?.parse().ok()?, next()?.parse().ok()?, next()?);
    (!stat.starts_with('Z')).then(|| Proc { pid, parent, cmd: rest.trim_end().to_string() })
}

/// What runs under each of these shells (none for a shell that ended). Waits a moment: a prompt starts `git` and the
/// like for an instant, which is not something that runs, so what is found is looked at twice.
pub fn running(shells: &[Option<u32>]) -> Vec<Vec<String>> {
    let look = || { let all = all(); shells.iter().map(|p| p.filter(|p| *p > 0).map(|p| under(&all, p)).unwrap_or_default()).collect::<Vec<_>>() };
    let first = look();
    if first.iter().all(|x| x.is_empty()) { return first }
    std::thread::sleep(std::time::Duration::from_millis(150));
    let second = look();
    first.iter().zip(second).map(|(a, b)| if a.is_empty() { vec![] } else { b }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn p(pid: u32, parent: u32, cmd: &str) -> Proc { Proc { pid, parent, cmd: cmd.into() } }

    #[test]
    fn a_waiting_shell_is_idle_and_a_program_is_not() {
        let all = [p(1, 0, "launchd"), p(10, 1, "-zsh"), p(11, 10, "/opt/x/gitstatusd-darwin-arm64 -G v1"), p(12, 10, "bash"),
            p(20, 1, "/bin/zsh -il"), p(21, 20, "/usr/local/bin/node /x/npm run dev"), p(22, 21, "node server.js"),
            p(30, 1, "/bin/zsh -il"), p(31, 30, "bash -l"), p(32, 31, "ssh someone@somewhere"),
            p(40, 1, "zsh"), p(41, 40, "bash build.sh"), p(50, 1, "zsh"), p(51, 50, "sh -c sleep 5")];
        assert!(under(&all, 10).is_empty(), "a prompt's helper and a shell inside the shell");
        assert_eq!(under(&all, 20), ["node /x/npm run dev"], "the program, not what it started");
        assert_eq!(under(&all, 30), ["ssh someone@somewhere"], "in the shell inside the shell");
        assert_eq!(under(&all, 40), ["bash build.sh"], "a script is a program");
        assert_eq!(under(&all, 50), ["sh -c sleep 5"]);
        assert!(under(&all, 99).is_empty(), "a shell that ended");
        assert_eq!(shown(&format!("/a/b/tool {}", "x".repeat(200))).chars().count(), 60);
    }
    #[test]
    fn a_line_of_ps_is_read() {
        assert_eq!(line("  501     1 Ss   /bin/zsh -il  "), Some(p(501, 1, "/bin/zsh -il")));
        assert_eq!(line("  502   501 Z+   <defunct>"), None);
    }
    /// A real shell of this machine: idle, then with a program, then idle again.
    #[test]
    fn a_real_shell_says_what_runs_in_it() {
        use std::io::Write;
        let mut c = std::process::Command::new("/bin/sh").stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn().unwrap();
        let pid = Some(c.id());
        assert_eq!(running(&[pid, None]), [Vec::<String>::new(), vec![]]);
        writeln!(c.stdin.as_mut().unwrap(), "sleep 47 &").unwrap();
        let mut got = vec![];
        for _ in 0..100 { got = running(&[pid]).remove(0); if !got.is_empty() { break } std::thread::sleep(std::time::Duration::from_millis(30)); }
        assert_eq!(got, ["sleep 47"]);
        writeln!(c.stdin.as_mut().unwrap(), "kill $!; wait; exit").unwrap();
        let _ = c.wait();
        assert!(running(&[pid])[0].is_empty());
    }
}
