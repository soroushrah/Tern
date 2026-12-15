//! (0.9.8) What Tern needs on a machine, checked on that machine (Settings → Tools, `/doctor`, the remote op "tools"):
//! Claude Code and git are required; the rest are optional, each tied to the feature that uses it. Each comes with what
//! it is for in plain words, whether it is there (and its version), and the command that installs it on this system.
use serde::{Deserialize, Serialize};
use std::process::{Command, Stdio};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub id: String, pub name: String,
    /// what in Tern needs it
    pub why: String,
    /// Tern cannot work without it
    pub required: bool,
    /// its version (or "found"); None: missing
    pub found: Option<String>,
    /// the command that installs it here (run in a terminal on this machine); None: see `help`
    pub install: Option<String>,
    /// where to get it when there is no command for this system
    pub help: Option<String>,
}

fn on_path(p: &str) -> bool { std::path::Path::new(p).is_file() }
/// The first line of `prog args` (stdout, else stderr), with the person's usual PATH; None when it does not run.
fn version(prog: &str, args: &[&str]) -> Option<String> {
    let mut c = Command::new(prog);
    c.args(args).env("PATH", crate::backend::extras::full_path()).stdin(Stdio::null());
    let o = crate::core::fsx::output(&mut c).ok()?;
    if !o.status.success() && o.stdout.is_empty() && o.stderr.is_empty() { return None }
    let t = if o.stdout.is_empty() { String::from_utf8_lossy(&o.stderr).to_string() } else { String::from_utf8_lossy(&o.stdout).to_string() };
    t.lines().map(str::trim).find(|l| !l.is_empty()).map(|l| l.chars().take(80).collect())
}
fn which(prog: &str) -> bool { crate::backend::extras::full_path().split(':').any(|d| on_path(&format!("{d}/{prog}"))) }

/// This system's package manager: the command that installs `pkg` (per manager's own package name).
fn pkg_install(names: &[(&str, &str)]) -> Option<String> {
    if cfg!(target_os = "macos") {
        return names.iter().find(|(m, _)| *m == "brew").filter(|_| which("brew")).map(|(_, p)| format!("brew install {p}"));
    }
    for (m, cmd) in [("apt", "sudo apt-get install -y"), ("dnf", "sudo dnf install -y"), ("yum", "sudo yum install -y"), ("pacman", "sudo pacman -S --noconfirm"), ("apk", "sudo apk add"), ("zypper", "sudo zypper install -y")] {
        let bin = match m { "apt" => "apt-get", x => x };
        if which(bin) { if let Some((_, p)) = names.iter().find(|(n, _)| *n == m) { return Some(format!("{cmd} {p}")) } }
    }
    None
}

/// Every tool, checked here.
pub fn check() -> Vec<Tool> {
    let mut v = vec![];
    // Claude Code: its own installer (curl, else wget, else curl first)
    let claude = crate::backend::claude_bin();
    let cv = version(&claude, &["--version"]).filter(|x| x.chars().any(|c| c.is_ascii_digit()));
    let install_claude = if which("curl") { Some(crate::core::claude_health::INSTALL.to_string()) } else if which("wget") { Some("wget -qO- https://claude.ai/install.sh | bash".into()) } else { pkg_install(&[("apt", "curl"), ("dnf", "curl"), ("yum", "curl"), ("pacman", "curl"), ("apk", "curl"), ("zypper", "curl")]).map(|c| format!("{c} && {}", crate::core::claude_health::INSTALL)) };
    v.push(Tool { id: "claude".into(), name: "Claude Code".into(), why: "Tern's chat, agents and automations (Anthropic's coding agent)".into(), required: true, found: cv, install: install_claude, help: Some("https://docs.claude.com/en/docs/claude-code/setup".into()) });
    // git
    let gv = version("git", &["--version"]).filter(|x| x.starts_with("git version"));
    let install_git = if cfg!(target_os = "macos") { Some("xcode-select --install".into()) } else { pkg_install(&[("apt", "git"), ("dnf", "git"), ("yum", "git"), ("pacman", "git"), ("apk", "git"), ("zypper", "git")]) };
    v.push(Tool { id: "git".into(), name: "git".into(), why: "changes, Review, worktrees and pull requests".into(), required: true, found: gv, install: install_git, help: Some("https://git-scm.com/downloads".into()) });
    // ssh: servers that do not run Tern
    let sv = version("ssh", &["-V"]).filter(|x| x.contains("SSH"));
    v.push(Tool { id: "ssh".into(), name: "ssh".into(), why: "databases and Docker on servers that do not run Tern, and installing a Tern Server on one (a server running Tern needs none)".into(), required: false, found: sv,
        install: if cfg!(target_os = "macos") { None } else { pkg_install(&[("apt", "openssh-client"), ("dnf", "openssh-clients"), ("yum", "openssh-clients"), ("pacman", "openssh"), ("apk", "openssh-client"), ("zypper", "openssh-clients")]) },
        help: Some(if cfg!(target_os = "macos") { "Part of macOS".into() } else { "Install OpenSSH's client with your system's package manager".into() }) });
    // Docker
    let dv = version(&crate::core::docker::docker_bin(), &["--version"]).filter(|x| x.to_lowercase().contains("docker"));
    v.push(Tool { id: "docker".into(), name: "Docker".into(), why: "the Docker view: containers, logs and commands".into(), required: false, found: dv,
        install: if cfg!(target_os = "macos") { which("brew").then(|| "brew install --cask docker".to_string()) } else { pkg_install(&[("apt", "docker.io"), ("dnf", "docker"), ("yum", "docker"), ("pacman", "docker"), ("apk", "docker"), ("zypper", "docker")]) },
        help: Some("https://docs.docker.com/get-docker/".into()) });
    v
}
/// Whether everything required is there.
pub fn ready(v: &[Tool]) -> bool { v.iter().all(|t| !t.required || t.found.is_some()) }

#[cfg(test)]
mod tests {
    #[test]
    fn every_tool_says_what_it_is_for_and_claude_and_git_are_required() {
        let v = super::check();
        let ids: Vec<&str> = v.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["claude", "git", "ssh", "docker"]);
        assert!(v.iter().all(|t| !t.why.is_empty()), "{v:?}");
        assert_eq!(v.iter().filter(|t| t.required).map(|t| t.id.as_str()).collect::<Vec<_>>(), ["claude", "git"]);
        // missing or not, there is a way to get each: a command for this system, or where to get it
        assert!(v.iter().all(|t| t.found.is_some() || t.install.is_some() || t.help.is_some()), "{v:?}");
    }
    #[test]
    fn a_missing_program_is_missing() { assert!(super::version("tern-no-such-program-0981", &["--version"]).is_none()); }
}
