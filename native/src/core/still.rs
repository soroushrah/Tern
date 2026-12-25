//! (0.18.2) A look (`--version`, is this tool here) downloads nothing. Many tools do at their first start: rustup's rustc a
//! whole toolchain, corepack's yarn and pnpm themselves, mise and uv what a project names. What works in a project (a
//! language helper, a formatter, a linter) is no look: it runs as the person and the project set it up.
use std::path::{Path, PathBuf};
use std::process::Command;

/// The switch of each of them. (What does not know its switch is not run for a look: `rust_analyzer`.)
const SWITCHES: [(&str, &str); 4] = [("RUSTUP_AUTO_INSTALL", "0"), ("COREPACK_ENABLE_NETWORK", "0"), ("MISE_AUTO_INSTALL", "false"), ("UV_PYTHON_DOWNLOADS", "never")];
/// For a program that is only asked its version.
pub fn still(c: &mut Command) -> &mut Command { c.envs(SWITCHES) }
fn home() -> PathBuf { PathBuf::from(super::lsp_recipes::home()) }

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
    fn a_look_is_told_to_fetch_nothing() {
        let mut c = Command::new("/usr/bin/env"); let out = still(&mut c).output().unwrap(); let t = String::from_utf8_lossy(&out.stdout).to_string();
        for l in ["RUSTUP_AUTO_INSTALL=0", "COREPACK_ENABLE_NETWORK=0", "MISE_AUTO_INSTALL=false", "UV_PYTHON_DOWNLOADS=never"] { assert!(t.lines().any(|x| x == l), "{l}"); }
    }
    /// The looks use it. What works in a project does not: one that pins its own Rust, Go, Node or Python is not held back.
    #[test]
    fn only_a_look_uses_it() {
        for (f, t) in [("lsp_recipes.rs", include_str!("lsp_recipes.rs")), ("runtimes.rs", include_str!("runtimes.rs")), ("tools.rs", include_str!("tools.rs"))] { assert_eq!(t.matches("still::still(").count(), 1, "{f}"); }
        for (f, t) in [("lsp.rs", include_str!("lsp.rs")), ("golint.rs", include_str!("golint.rs")), ("files/formatters.rs", include_str!("files/formatters.rs")), ("remote/host.rs", include_str!("remote/host.rs")), ("dap.rs", include_str!("dap.rs"))] { assert!(!t.contains("still::"), "{f}"); }
        let run = concat!("Command::new(\"", "rustup\")"); assert!(!include_str!("lsp_recipes.rs").contains(run), "looked for on the disk");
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
