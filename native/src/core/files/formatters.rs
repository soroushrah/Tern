//! Code formatters (Prettier, rustfmt, gofmt and others). (0.11.4) Moved here from the earlier web-view app (src-tauri), where Tern's first backend lived.
use std::{fs, path::{Path, PathBuf}, process::Command};
use crate::backend::extras::{home, full_path};
use crate::core::installs;
use crate::core::lsp_recipes::{servers_dir, Install, Recipe, NODE};
/// (0.18.2) The formatters Tern can set up when a project has none, through core/installs.rs (asked first), into
/// Tern's folder: never into the system or the person's Python. Python's is Ruff, the language helper's.
pub const RECIPES: &[Recipe] = &[
    Recipe { id: "prettier", group: "prettier", language: "Prettier", label: "Prettier", bins: &[("prettier", &["--write"])], install: Install::Npm(&["prettier@3.10.3"]), runtime: Some(NODE), note: "" },
    Recipe { id: "pint", group: "pint", language: "PHP", label: "Laravel Pint", bins: &[("pint", &[])], install: Install::Composer("laravel/pint:^1"), runtime: None, note: "" },
    Recipe { id: "rustfmt", group: "rustfmt", language: "Rust", label: "rustfmt", bins: &[("rustfmt", &[])], install: Install::Rustup("rustfmt", &[]), runtime: None, note: "" },
];
// ---------------------------------------------------------------- formatters
fn tools_dir() -> PathBuf {
    PathBuf::from(home()).join(".tern/tools")
}
/// First executable called `name` on the usual PATH plus the places Tern's own installs land.
fn find_tool(name: &str) -> Option<PathBuf> {
    let mut dirs: Vec<PathBuf> = full_path().split(':').map(PathBuf::from).collect();
    dirs.push(PathBuf::from(home()).join(".local/bin"));
    dirs.push(tools_dir().join("bin"));
    if let Ok(rd) = fs::read_dir(PathBuf::from(home()).join("Library/Python")) { for e in rd.flatten() { dirs.push(e.path().join("bin")); } }
    dirs.into_iter().map(|d| d.join(name)).find(|p| p.is_file())
}
/// `edition = "2021"` from the nearest Cargo.toml at the project root; rustfmt defaults to 2015 without it.
pub fn cargo_edition(root: &Path) -> String {
    fs::read_to_string(root.join("Cargo.toml")).ok()
        .and_then(|t| t.lines().find_map(|l| { let l = l.trim(); l.strip_prefix("edition").and_then(|r| r.split('"').nth(1)).map(String::from) }))
        .unwrap_or_else(|| "2021".into())
}

pub fn formatter_for(root: &Path, file: &Path) -> Option<(String, Vec<String>)> {
    let ext = file.extension()?.to_string_lossy().to_lowercase();
    let f = file.to_string_lossy().to_string();
    let local = |rel: &str| root.join(rel).is_file().then(|| root.join(rel).to_string_lossy().to_string());
    let s = |p: PathBuf| p.to_string_lossy().to_string();
    match ext.as_str() {
        // project's own Pint / php-cs-fixer first (matches its pint.json), else Tern's global Pint
        "php" => local("vendor/bin/pint").map(|b| (b, vec![f.clone()]))
            .or_else(|| local("vendor/bin/php-cs-fixer").map(|b| (b, vec!["fix".into(), f.clone()])))
            .or_else(|| [tools_dir().join("pint/vendor/bin/pint"), servers_dir().join("composer/vendor/bin/pint")].into_iter().find(|p| p.is_file()).map(|p| (s(p), vec![f.clone()]))),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "json" | "css" | "scss" | "md" | "yml" | "yaml" | "html" | "vue" => local("node_modules/.bin/prettier")
            .or_else(|| { let p = servers_dir().join("node_modules/.bin/prettier"); p.is_file().then(|| s(p)) })
            .map(|b| (b, vec!["--write".into(), f])),
        // the project's virtualenv's Ruff / Black first; Black first when the project configures Black (and not Ruff);
        // Tern's own Ruff (the language helper's) last
        "py" => {
            let venv = [".venv", "venv", "env"].iter().map(|v| root.join(v).join("bin")).find(|b| b.is_dir());
            let tool = |n: &str| venv.as_ref().map(|b| b.join(n)).filter(|p| p.is_file()).or_else(|| find_tool(n));
            let py = fs::read_to_string(root.join("pyproject.toml")).unwrap_or_default();
            let black_first = py.contains("[tool.black]") && !py.contains("[tool.ruff") && !root.join("ruff.toml").is_file() && !root.join(".ruff.toml").is_file();
            let ruff = || tool("ruff").or_else(|| { let p = servers_dir().join("py/ruff/bin/ruff"); p.is_file().then_some(p) }).map(|p| (s(p), vec!["format".into(), f.clone()]));
            let black = || tool("black").map(|p| (s(p), vec![f.clone()]));
            if black_first { black().or_else(ruff) } else { ruff().or_else(black) }
        }
        "rs" => find_tool("rustfmt").map(|p| (s(p), vec!["--edition".into(), cargo_edition(root), f])),
        _ => None,
    }
}

/// The formatter Tern can set up for a file (its name in core/installs.rs).
fn formatter_tool(ext: &str) -> Option<&'static str> {
    Some(match ext { "php" => "pint", "ts" | "tsx" | "js" | "jsx" | "mjs" | "json" | "css" | "scss" | "md" | "yml" | "yaml" | "html" | "vue" => "prettier", "py" => "ruff", "rs" => "rustfmt", _ => return None })
}

/// Format a file on this machine. Without a formatter: set up when the person said yes to it, else an error that says
/// what is missing (`installs::wanted` finds the tool in it, and the window offers Install).
pub async fn format_file(root: String, path: String) -> Result<String, String> {
    let ext = Path::new(&path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut found = formatter_for(Path::new(&root), Path::new(&path));
    if found.is_none() {
        let id = formatter_tool(&ext).ok_or("No formatter for this file type")?;
        let mut st = installs::start(id, &root)?;
        while st.state == "running" { std::thread::sleep(std::time::Duration::from_millis(150)); st = installs::state(id); }
        if let Some(e) = st.error { return Err(e) }
        found = formatter_for(Path::new(&root), Path::new(&path));
    }
    let Some((bin, args)) = found else { return Err("The formatter was set up, but Tern does not find it".into()) };
    let o = crate::core::still::still_in(Command::new(&bin).args(&args).current_dir(&root).env("PATH", full_path()), Path::new(&root)).output().map_err(|e| e.to_string())?;
    let name = Path::new(&bin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(bin);
    if o.status.success() { Ok(name) } else { Err(format!("{name}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))) }
}

/// Reformat a file of another machine there: the tool's name. (0.18.2) An older Tern there would install a missing
/// formatter by itself: the person is asked here first. Waits.
pub fn format_there(root: &str, path: &str) -> Result<String, String> {
    use crate::core::remote::call;
    let args = serde_json::json!({"root": root, "path": path});
    let ext = Path::new(path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if let Some(id) = formatter_tool(&ext) { if !call(path, "formatter_here", args.clone()).is_ok_and(|v| v.is_string()) { installs::gate(root, id)?; } }
    Ok(call(path, "format", args)?["tool"].as_str().unwrap_or("the formatter").to_string())
}

pub fn formatter_name(root: String, path: String) -> Option<String> {
    formatter_for(Path::new(&root), Path::new(&path)).map(|(b, _)| Path::new(&b).file_name().unwrap().to_string_lossy().to_string())
}


#[cfg(test)]
mod install_tests {
    /// (0.18.2) Reformat Code without a formatter here says what is missing; it installs none by itself.
    #[test]
    fn reformat_never_installs_a_formatter_by_itself() {
        let d = std::env::temp_dir().join(format!("tern-fmt-ask-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let f = d.join("a.php"); std::fs::write(&f, "<?php\n").unwrap();
        if super::formatter_for(&d, &f).is_some() { return }
        let e = futures::executor::block_on(super::format_file(d.to_string_lossy().into(), f.to_string_lossy().into())).unwrap_err();
        assert_eq!(crate::core::installs::wanted(&e).map(|p| p.id), Some("pint"), "{e}");
        assert_eq!(crate::core::installs::state("pint").state, "none");
        let _ = std::fs::remove_dir_all(&d);
    }
}
