//! (0.18.2) What Tern starts by itself (a language engine, a formatter, `--version`) fetches no other program behind the
//! person's back. Many tools do at their first start: rustup's rustc and rust-analyzer a whole toolchain, corepack's yarn
//! and pnpm themselves, mise and uv what a project names, Go another Go. In the person's terminals, their Run tasks and
//! Claude's commands everything is as they set it up.
use std::path::{Path, PathBuf};
use std::process::Command;

/// The switch of each of them. (What does not know its switch is not run for a look: `rust_analyzer`.)
const SWITCHES: [(&str, &str); 4] = [("RUSTUP_AUTO_INSTALL", "0"), ("COREPACK_ENABLE_NETWORK", "0"), ("MISE_AUTO_INSTALL", "false"), ("UV_PYTHON_DOWNLOADS", "never")];
/// For every program Tern starts by itself.
pub fn still(c: &mut Command) -> &mut Command { c.envs(SWITCHES) }
/// The same for one that works in a project: Go also keeps to the ones that are here.
pub fn still_in<'a>(c: &'a mut Command, folder: &Path) -> &'a mut Command {
    if go_missing(folder, &gopath_mod(), &go_env_file()) { c.env("GOTOOLCHAIN", "local"); }
    still(c)
}

fn home() -> PathBuf { PathBuf::from(super::lsp_recipes::home()) }
fn gopath_mod() -> PathBuf {
    let var = |k: &str| std::env::var(k).ok().filter(|v| !v.is_empty());
    var("GOMODCACHE").map(PathBuf::from).unwrap_or_else(|| var("GOPATH").and_then(|p| p.split(':').next().map(PathBuf::from)).unwrap_or_else(|| home().join("go")).join("pkg/mod"))
}
/// Where `go env -w` writes.
fn go_env_file() -> PathBuf {
    std::env::var("GOENV").map(PathBuf::from).unwrap_or_else(|_| if cfg!(target_os = "macos") { home().join("Library/Application Support/go/env") } else { std::env::var("XDG_CONFIG_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".config")).join("go/env") })
}
/// The project asks for a Go that Go did not fetch before: starting it would download one. (Which Go is used stays the
/// person's when they chose it themselves.)
fn go_missing(folder: &Path, cache: &Path, env_file: &Path) -> bool {
    let Some(t) = folder.ancestors().find_map(|d| std::fs::read_to_string(d.join("go.work")).or_else(|_| std::fs::read_to_string(d.join("go.mod"))).ok()) else { return false };
    if std::env::var("GOTOOLCHAIN").is_ok_and(|v| !v.is_empty()) || std::fs::read_to_string(env_file).is_ok_and(|e| e.lines().any(|l| l.starts_with("GOTOOLCHAIN="))) { return false }
    let line = |k: &str| t.lines().find_map(|l| l.trim().strip_prefix(k).map(|v| v.split("//").next().unwrap_or("").trim().to_string()));
    let Some(want) = line("toolchain ").filter(|v| v.starts_with("go")).or_else(|| line("go ").map(|v| format!("go{v}"))) else { return false };
    let name = format!("toolchain@v0.0.1-{want}");
    !std::fs::read_dir(cache.join("golang.org")).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().strip_prefix(name.as_str()).is_some_and(|r| r.starts_with('.')))
}

/// rust-analyzer of the person's own toolchain, looked for on the disk: the project's (rust-toolchain.toml), else the default.
/// (`rustup which` downloads the toolchain when it is not there, up to 1.27 with no way to say no.)
pub fn rust_analyzer(root: &Path) -> Option<PathBuf> {
    let base = std::env::var("RUSTUP_HOME").ok().filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| home().join(".rustup"));
    rust_analyzer_in(&base, root, std::env::var("RUSTUP_TOOLCHAIN").ok())
}
fn rust_analyzer_in(base: &Path, root: &Path, chosen: Option<String>) -> Option<PathBuf> {
    let read = |p: PathBuf| std::fs::read_to_string(p).ok();
    let value = |t: &str, k: &str| t.lines().find_map(|l| l.trim().strip_prefix(k).and_then(|r| r.trim_start().strip_prefix('=')).map(|v| v.split('#').next().unwrap_or("").trim().trim_matches(['"', '\'']).to_string()));
    let set = read(base.join("settings.toml"));
    let project = root.ancestors().find_map(|d| {
        if let Some(t) = set.as_deref().and_then(|s| value(s, &format!("\"{}\"", d.display()))) { return Some(t) }
        let t = read(d.join("rust-toolchain")).or_else(|| read(d.join("rust-toolchain.toml")))?;
        value(&t, "channel").or_else(|| t.lines().map(str::trim).find(|l| !l.is_empty() && !l.contains(['=', '['])).map(str::to_string))
    });
    let dirs: Vec<PathBuf> = std::fs::read_dir(base.join("toolchains")).into_iter().flatten().flatten().map(|e| e.path()).collect();
    // "stable" is the folder "stable-aarch64-apple-darwin"
    let find = |name: String| dirs.iter().find(|d| d.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n == name.as_str() || n.strip_prefix(name.as_str()).is_some_and(|r| r.starts_with('-')) })).map(|d| d.join("bin/rust-analyzer")).filter(|p| p.is_file());
    [chosen.filter(|v| !v.is_empty()), project, set.as_deref().and_then(|s| value(s, "default_toolchain"))].into_iter().flatten().find_map(find)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder(name: &str) -> PathBuf { let d = std::env::temp_dir().join(format!("tern-still-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap(); d }
    fn put(p: PathBuf, t: &str) { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, t).unwrap(); }

    #[test]
    fn a_program_started_by_tern_is_told_to_fetch_nothing() {
        let mut c = Command::new("/usr/bin/env"); let out = still(&mut c).output().unwrap(); let t = String::from_utf8_lossy(&out.stdout).to_string();
        for l in ["RUSTUP_AUTO_INSTALL=0", "COREPACK_ENABLE_NETWORK=0", "MISE_AUTO_INSTALL=false", "UV_PYTHON_DOWNLOADS=never"] { assert!(t.lines().any(|x| x == l), "{l}"); }
    }
    /// Every place that starts a tool without the person's asking uses it.
    #[test]
    fn every_start_of_a_tool_uses_it() {
        for (f, t) in [("lsp.rs", include_str!("lsp.rs")), ("lsp_recipes.rs", include_str!("lsp_recipes.rs")), ("golint.rs", include_str!("golint.rs")), ("runtimes.rs", include_str!("runtimes.rs")), ("tools.rs", include_str!("tools.rs")), ("files/formatters.rs", include_str!("files/formatters.rs")), ("remote/host.rs", include_str!("remote/host.rs"))] { assert!(t.contains("still::still"), "{f}"); }
        let run = concat!("Command::new(\"", "rustup\")"); assert!(!include_str!("lsp_recipes.rs").contains(run), "looked for on the disk");
    }
    #[test]
    fn go_fetches_no_other_go() {
        let d = folder("go"); let (cache, env) = (d.join("mod"), d.join("env")); let p = d.join("p/cmd/x"); std::fs::create_dir_all(&p).unwrap();
        assert!(!go_missing(&p, &cache, &env), "no Go project");
        put(d.join("p/go.mod"), "module x\n\ngo 1.24.0\n\ntoolchain go1.25.4 // newer\n"); assert!(go_missing(&p, &cache, &env));
        std::fs::create_dir_all(cache.join("golang.org/toolchain@v0.0.1-go1.25.40.darwin-arm64x")).unwrap(); assert!(go_missing(&p, &cache, &env) , "another version");
        std::fs::create_dir_all(cache.join("golang.org/toolchain@v0.0.1-go1.25.4.darwin-arm64")).unwrap(); assert!(!go_missing(&p, &cache, &env), "it is here: used");
        put(d.join("p/go.mod"), "module x\ngo 1.26.1\n"); assert!(go_missing(&p, &cache, &env));
        put(env.clone(), "GOTOOLCHAIN=go1.26.1\n"); assert!(!go_missing(&p, &cache, &env), "the person chose it");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn rust_analyzer_is_found_with_no_rustup_run() {
        let d = folder("rs"); let (base, p) = (d.join("rustup"), d.join("p")); std::fs::create_dir_all(p.join("crate")).unwrap(); let p = p.join("crate");
        assert_eq!(rust_analyzer_in(&base, &p, None), None, "no toolchain: nothing is found, nothing is fetched");
        put(base.join("settings.toml"), "version = \"12\"\ndefault_toolchain = \"stable-aarch64-apple-darwin\"\n\n[overrides]\n");
        let of = |n: &str| base.join("toolchains").join(n).join("bin/rust-analyzer"); assert_eq!(rust_analyzer_in(&base, &p, None), None);
        put(of("stable-aarch64-apple-darwin"), ""); assert_eq!(rust_analyzer_in(&base, &p, None), Some(of("stable-aarch64-apple-darwin")));
        put(d.join("p/rust-toolchain.toml"), "[toolchain]\nchannel = \"1.90\"\n"); assert_eq!(rust_analyzer_in(&base, &p, None), Some(of("stable-aarch64-apple-darwin")), "the project's is not here: the default");
        put(of("1.90-aarch64-apple-darwin"), ""); assert_eq!(rust_analyzer_in(&base, &p, None), Some(of("1.90-aarch64-apple-darwin")));
        std::fs::remove_file(d.join("p/rust-toolchain.toml")).unwrap(); put(d.join("p/rust-toolchain"), "1.90\n"); assert_eq!(rust_analyzer_in(&base, &p, None), Some(of("1.90-aarch64-apple-darwin")));
        assert_eq!(rust_analyzer_in(&base, &p, Some("stable".into())), Some(of("stable-aarch64-apple-darwin")));
        let _ = std::fs::remove_dir_all(&d);
    }
}
