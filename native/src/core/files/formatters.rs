//! Code formatters (Prettier, rustfmt, gofmt and others). (0.11.4) Moved here from the earlier web-view app (src-tauri), where Tern's first backend lived.
use std::{fs, path::{Path, PathBuf}, process::Command};
use crate::backend::extras::{home, full_path};
fn servers_dir() -> PathBuf { PathBuf::from(home()).join(".tern/servers") }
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
            .or_else(|| { let p = tools_dir().join("pint/vendor/bin/pint"); p.is_file().then(|| (s(p), vec![f.clone()])) }),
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

/// One-time setup for a language's default formatter (what PhpStorm ships built in).
fn formatter_install_script(ext: &str) -> Option<String> {
    Some(match ext {
        "php" => "mkdir -p ~/.tern/tools/pint && cd ~/.tern/tools/pint && composer require laravel/pint --no-interaction --no-progress".into(),
        "ts" | "tsx" | "js" | "jsx" | "mjs" | "json" | "css" | "scss" | "md" | "yml" | "yaml" | "html" | "vue" => "npm i --prefix ~/.tern/servers prettier".into(),
        "py" => "if command -v uv >/dev/null 2>&1; then uv tool install ruff; else python3 -m pip install --user --break-system-packages ruff; fi".into(),
        "rs" => "rustup component add rustfmt".into(),
        _ => return None,
    })
}

pub async fn format_file(root: String, path: String) -> Result<String, String> {
    let ext = Path::new(&path).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    let mut found = formatter_for(Path::new(&root), Path::new(&path));
    if found.is_none() {
        let script = formatter_install_script(&ext).ok_or("No formatter for this file type")?;
        let o = Command::new(if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/bash" }).args(["-lc", &script]).env("PATH", full_path()).output().map_err(|e| e.to_string())?;
        found = formatter_for(Path::new(&root), Path::new(&path));
        if found.is_none() { return Err(format!("Could not set up a formatter automatically: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)).chars().take(300).collect::<String>()); }
    }
    let (bin, args) = found.unwrap();
    let o = Command::new(&bin).args(&args).current_dir(&root).env("PATH", full_path()).output().map_err(|e| e.to_string())?;
    let name = Path::new(&bin).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or(bin);
    if o.status.success() { Ok(name) } else { Err(format!("{name}: {}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))) }
}

pub fn formatter_name(root: String, path: String) -> Option<String> {
    formatter_for(Path::new(&root), Path::new(&path)).map(|(b, _)| Path::new(&b).file_name().unwrap().to_string_lossy().to_string())
}

