//! (0.8.5) Package managers, read from a project's manifests and lockfiles where the project is (this Mac, a Tern
//! Server, a codespace): composer; npm / pnpm / yarn / bun (by lockfile, like Run tasks); pip / poetry / uv / pipenv;
//! cargo; go modules; maven / gradle; bundler. For each: the real commands to install, add, remove and list outdated
//! packages (they run in a terminal tab the user watches, never by themselves), and whether its packages folder
//! (vendor/, node_modules/, .venv/) is missing or older than the lockfile (the "Install dependencies" bar).
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// A package manager of a project.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Manager {
    /// "composer", "npm", "pnpm", "yarn", "bun", "pip", "poetry", "uv", "pipenv", "cargo", "go", "maven", "gradle", "bundler"
    pub id: String,
    /// as shown: "npm", "Composer", "uv"…
    pub name: String,
    /// the file it reads ("package.json") and its lockfile ("" without one)
    pub manifest: String,
    #[serde(default)] pub lock: String,
    /// its packages folder in the project ("node_modules", "vendor", ".venv"; "" when it keeps them elsewhere)
    #[serde(default)] pub deps: String,
    /// "missing" (the folder is not there), "stale" (older than the lockfile), "ok", or "" (nothing to check here)
    #[serde(default)] pub state: String,
    /// what is wrong, in plain words ("node_modules is missing")
    #[serde(default)] pub why: String,
    /// the bar's signature: dismissed for this state of the lockfile, back when it changes
    #[serde(default)] pub sig: String,
    /// the commands ("" when the manager has none for it)
    #[serde(default)] pub install: String,
    #[serde(default)] pub outdated: String,
    /// add and remove: with `{pkg}` where the names go, `{dev}` for the dev flag
    #[serde(default)] pub add: String,
    #[serde(default)] pub add_dev: String,
    #[serde(default)] pub remove: String,
}

/// A name (or several, with versions: "lodash@^4", "symfony/console:^6", "requests>=2") for the shell: every word in
/// single quotes (an embedded ' escaped), always, so nothing in it runs or expands in any shell (zsh's EXTENDED_GLOB
/// reads `^`, its EQUALS a leading `=`, and the user's shell may set either).
pub fn quote_names(names: &str) -> String { names.split_whitespace().map(sq).collect::<Vec<_>>().join(" ") }
/// One word in single quotes.
pub fn sq(s: &str) -> String { format!("'{}'", s.replace('\'', "'\\''")) }
/// A path or a word for the shell: as it is when it has only characters no shell treats specially (letters, digits,
/// `_ - . / @ : + ,`, not starting with `-`), else in single quotes.
pub fn sh_quote(s: &str) -> String { if !s.is_empty() && !s.starts_with('-') && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_./@:+,".contains(c)) { s.to_string() } else { sq(s) } }
/// A name that would be read as an option of the manager (`--registry=…`): refused.
fn bad_name(names: &str) -> Option<&str> { names.split_whitespace().find(|n| n.starts_with('-')) }

impl Manager {
    /// The command that adds these packages (None: the manager has no such command, e.g. Maven).
    pub fn add_cmd(&self, names: &str, dev: bool) -> Option<String> {
        let t = if dev && !self.add_dev.is_empty() { &self.add_dev } else { &self.add };
        (!t.is_empty() && !names.trim().is_empty() && bad_name(names).is_none()).then(|| t.replace("{pkg}", &quote_names(names)))
    }
    pub fn remove_cmd(&self, names: &str) -> Option<String> { (!self.remove.is_empty() && !names.trim().is_empty() && bad_name(names).is_none()).then(|| self.remove.replace("{pkg}", &quote_names(names))) }
    /// Whether "Install dependencies" should be offered (its folder is missing or older than the lockfile).
    pub fn needs_install(&self) -> bool { matches!(self.state.as_str(), "missing" | "stale") && !self.install.is_empty() }
}

fn mtime(p: &Path) -> Option<std::time::SystemTime> { std::fs::metadata(p).and_then(|m| m.modified()).ok() }
fn secs(t: Option<std::time::SystemTime>) -> u64 { t.and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs()).unwrap_or(0) }

/// The state of a packages folder: missing, or older than the lockfile (its marker file: what the manager writes at
/// each install; a second of slack for file systems that round).
fn check(root: &Path, m: &mut Manager, markers: &[&str]) {
    if m.deps.is_empty() { return }
    let dir = root.join(&m.deps);
    let src = if m.lock.is_empty() { &m.manifest } else { &m.lock };
    let lock_t = mtime(&root.join(src));
    if !dir.is_dir() {
        m.state = "missing".into(); m.why = format!("{} is missing", m.deps);
    } else {
        let mark = markers.iter().map(|x| root.join(x)).filter_map(|p| mtime(&p)).max().or_else(|| mtime(&dir));
        match (lock_t, mark) {
            (Some(l), Some(k)) if l > k + std::time::Duration::from_secs(1) => { m.state = "stale".into(); m.why = format!("{src} changed since {} was installed", m.deps); }
            _ => m.state = "ok".into(),
        }
    }
    m.sig = format!("{}:{}:{}", m.id, m.state, secs(lock_t));
}
fn has(root: &Path, f: &str) -> bool { root.join(f).exists() }
fn read(root: &Path, f: &str) -> Option<String> { std::fs::read_to_string(root.join(f)).ok() }
fn json(root: &Path, f: &str) -> Option<Value> { read(root, f).and_then(|t| serde_json::from_str(&t).ok()) }
fn any_deps(v: &Value, keys: &[&str]) -> bool { keys.iter().any(|k| v[*k].as_object().is_some_and(|o| !o.is_empty())) }
/// The site-packages folders of a virtualenv (written to at each install).
fn site_packages(venv: &Path) -> Vec<String> {
    let mut v = vec![venv.join("pyvenv.cfg").to_string_lossy().to_string()];
    if let Ok(rd) = std::fs::read_dir(venv.join("lib")) { for e in rd.flatten() { v.push(e.path().join("site-packages").to_string_lossy().to_string()); } }
    v
}
fn m(id: &str, name: &str, manifest: &str, lock: &str, deps: &str, install: &str, add: &str, add_dev: &str, remove: &str, outdated: &str) -> Manager {
    Manager { id: id.into(), name: name.into(), manifest: manifest.into(), lock: lock.into(), deps: deps.into(), install: install.into(), add: add.into(), add_dev: add_dev.into(), remove: remove.into(), outdated: outdated.into(), ..Default::default() }
}

/// The JavaScript package manager: the `packageManager` field, overridden by a lockfile (as Run tasks read it).
pub fn js_manager(root: &Path) -> &'static str {
    let mut pm = "npm";
    if let Some(p) = json(root, "package.json").and_then(|p| p["packageManager"].as_str().map(str::to_string)) { for n in ["pnpm", "yarn", "bun", "npm"] { if p.starts_with(n) { pm = n; } } }
    if has(root, "pnpm-lock.yaml") { "pnpm" } else if has(root, "yarn.lock") { "yarn" } else if has(root, "bun.lockb") || has(root, "bun.lock") { "bun" } else if has(root, "package-lock.json") { "npm" } else { pm }
}

/// Every package manager of a project, here (a folder of this machine).
pub fn detect(root: &Path) -> Vec<Manager> {
    let mut out = vec![];
    // PHP
    if let Some(c) = json(root, "composer.json") {
        let mut x = m("composer", "Composer", "composer.json", if has(root, "composer.lock") { "composer.lock" } else { "" }, "vendor", "composer install", "composer require {pkg}", "composer require --dev {pkg}", "composer remove {pkg}", "composer outdated --direct");
        // only PHP itself and extensions required: nothing to install
        let real = |k: &str| c[k].as_object().is_some_and(|o| o.keys().any(|n| n != "php" && !n.starts_with("ext-")));
        if real("require") || real("require-dev") { check(root, &mut x, &["vendor/composer/installed.json", "vendor/autoload.php"]); }
        out.push(x);
    }
    // JavaScript: one manager, by its lockfile
    if let Some(p) = json(root, "package.json") {
        let pm = js_manager(root);
        let mut x = match pm {
            "pnpm" => m("pnpm", "pnpm", "package.json", "pnpm-lock.yaml", "node_modules", "pnpm install", "pnpm add {pkg}", "pnpm add -D {pkg}", "pnpm remove {pkg}", "pnpm outdated"),
            "yarn" => m("yarn", "Yarn", "package.json", "yarn.lock", "node_modules", "yarn install", "yarn add {pkg}", "yarn add -D {pkg}", "yarn remove {pkg}", "yarn outdated"),
            "bun" => m("bun", "Bun", "package.json", if has(root, "bun.lock") { "bun.lock" } else { "bun.lockb" }, "node_modules", "bun install", "bun add {pkg}", "bun add -d {pkg}", "bun remove {pkg}", "bun outdated"),
            _ => m("npm", "npm", "package.json", "package-lock.json", "node_modules", "npm install", "npm install {pkg}", "npm install -D {pkg}", "npm uninstall {pkg}", "npm outdated"),
        };
        if !has(root, &x.lock) { x.lock.clear(); }
        // Yarn Plug'n'Play keeps no node_modules: its .pnp.cjs is the install
        if pm == "yarn" && has(root, ".pnp.cjs") { x.deps = ".yarn".into(); }
        if any_deps(&p, &["dependencies", "devDependencies", "optionalDependencies"]) { check(root, &mut x, &["node_modules/.package-lock.json", "node_modules/.modules.yaml", "node_modules/.yarn-integrity", "node_modules/.yarn-state.yml", ".pnp.cjs"]); }
        out.push(x);
    }
    // Python
    let py = read(root, "pyproject.toml").and_then(|t| toml::from_str::<toml::Value>(&t).ok());
    let tool = |n: &str| py.as_ref().and_then(|d| d.get("tool")).and_then(|t| t.get(n)).is_some();
    let home = std::env::var("HOME").unwrap_or_default();
    let venv = crate::core::lsp_recipes::python_env(root, &home);
    let rel_venv = venv.as_ref().and_then(|v| v.venv.strip_prefix(root).ok().map(|r| r.to_string_lossy().to_string()));
    if has(root, "uv.lock") || tool("uv") {
        let mut x = m("uv", "uv", "pyproject.toml", if has(root, "uv.lock") { "uv.lock" } else { "" }, ".venv", "uv sync", "uv add {pkg}", "uv add --dev {pkg}", "uv remove {pkg}", "uv pip list --outdated");
        let sp = site_packages(&root.join(".venv")); check(root, &mut x, &sp.iter().map(String::as_str).collect::<Vec<_>>()); out.push(x);
    } else if tool("poetry") || has(root, "poetry.lock") {
        let mut x = m("poetry", "Poetry", "pyproject.toml", if has(root, "poetry.lock") { "poetry.lock" } else { "" }, "", "poetry install", "poetry add {pkg}", "poetry add --group dev {pkg}", "poetry remove {pkg}", "poetry show --outdated");
        // Poetry's environment is often in its own cache: found the way the Python helper finds it
        match &venv {
            Some(v) => { let sp = site_packages(&v.venv); let lock_t = mtime(&root.join(if x.lock.is_empty() { "pyproject.toml" } else { &x.lock })); let mark = sp.iter().filter_map(|p| mtime(Path::new(p))).max();
                x.deps = rel_venv.clone().unwrap_or_else(|| v.venv.to_string_lossy().to_string());
                if let (Some(l), Some(k)) = (lock_t, mark) { if l > k + std::time::Duration::from_secs(1) { x.state = "stale".into(); x.why = format!("{} changed since the environment was installed", if x.lock.is_empty() { "pyproject.toml" } else { "poetry.lock" }); } else { x.state = "ok".into(); } }
                x.sig = format!("poetry:{}:{}", x.state, secs(lock_t)); }
            None => { x.state = "missing".into(); x.why = "Its virtual environment is not made yet".into(); x.sig = format!("poetry:missing:{}", secs(mtime(&root.join("pyproject.toml")))); }
        }
        out.push(x);
    } else if has(root, "Pipfile") {
        out.push(m("pipenv", "Pipenv", "Pipfile", if has(root, "Pipfile.lock") { "Pipfile.lock" } else { "" }, "", "pipenv install", "pipenv install {pkg}", "pipenv install --dev {pkg}", "pipenv uninstall {pkg}", "pipenv update --outdated"));
    } else if has(root, "requirements.txt") || py.is_some() || has(root, "setup.py") {
        // plain pip, always into the project's virtualenv (made first when there is none)
        let v = rel_venv.clone().unwrap_or(".venv".into());
        let pip = format!("{}/bin/pip", sh_quote(&v));
        let what = if has(root, "requirements.txt") { "-r requirements.txt" } else { "-e ." };
        let install = if venv.is_some() { format!("{pip} install {what}") } else { format!("python3 -m venv .venv && .venv/bin/pip install {what}") };
        let mut x = m("pip", "pip", if has(root, "requirements.txt") { "requirements.txt" } else if py.is_some() { "pyproject.toml" } else { "setup.py" }, "", &v, &install, &format!("{pip} install {{pkg}}"), "", &format!("{pip} uninstall -y {{pkg}}"), &format!("{pip} list --outdated"));
        if venv.is_none() { x.add = format!("python3 -m venv .venv && .venv/bin/pip install {{pkg}}"); }
        let sp = site_packages(&root.join(&v)); check(root, &mut x, &sp.iter().map(String::as_str).collect::<Vec<_>>()); out.push(x);
    }
    // Rust, Go, Java: they fetch what they need at the first build (nothing to check here)
    if has(root, "Cargo.toml") { out.push(m("cargo", "Cargo", "Cargo.toml", if has(root, "Cargo.lock") { "Cargo.lock" } else { "" }, "", "cargo fetch", "cargo add {pkg}", "cargo add --dev {pkg}", "cargo remove {pkg}", "cargo update --dry-run")); }
    if has(root, "go.mod") { out.push(m("go", "Go modules", "go.mod", if has(root, "go.sum") { "go.sum" } else { "" }, "", "go mod download", "go get {pkg}", "", "go get {pkg}@none", "go list -u -m all")); }
    if has(root, "pom.xml") { let mvn = if has(root, "mvnw") { "./mvnw" } else { "mvn" }; out.push(m("maven", "Maven", "pom.xml", "", "", &format!("{mvn} dependency:resolve"), "", "", "", &format!("{mvn} versions:display-dependency-updates"))); }
    else if has(root, "build.gradle") || has(root, "build.gradle.kts") { let g = if has(root, "gradlew") { "./gradlew" } else { "gradle" }; out.push(m("gradle", "Gradle", if has(root, "build.gradle.kts") { "build.gradle.kts" } else { "build.gradle" }, "", "", &format!("{g} dependencies"), "", "", "", "")); }
    // Ruby: gems in the project only when Bundler was told so (vendor/bundle)
    if has(root, "Gemfile") {
        let mut x = m("bundler", "Bundler", "Gemfile", if has(root, "Gemfile.lock") { "Gemfile.lock" } else { "" }, "", "bundle install", "bundle add {pkg}", "bundle add {pkg} --group development", "bundle remove {pkg}", "bundle outdated");
        if read(root, ".bundle/config").is_some_and(|c| c.contains("vendor/bundle")) { x.deps = "vendor/bundle".into(); check(root, &mut x, &[]); }
        out.push(x);
    }
    out
}

/// The managers of a project where it is: here, or asked of the machine that has it.
pub fn detect_any(root: &str) -> Result<Vec<Manager>, String> {
    if crate::core::remote::is_remote(root) { return crate::core::remote::call_as(root, "packages", serde_json::json!({"root": root})) }
    Ok(detect(Path::new(root)))
}

/// The managers as Claude reads them (tern_packages list).
pub fn text(ms: &[Manager]) -> String {
    if ms.is_empty() { return "No package manager found in this project (no composer.json, package.json, pyproject.toml, requirements.txt, Pipfile, Cargo.toml, go.mod, pom.xml, build.gradle or Gemfile)".into() }
    let mut s = String::from("Package managers of this project (tern_packages op install / add / remove / outdated runs one in a terminal tab the user watches):\n");
    for x in ms {
        s.push_str(&format!("- {} (id {}) · {}{}", x.name, x.id, x.manifest, if x.lock.is_empty() { String::new() } else { format!(" + {}", x.lock) }));
        match x.state.as_str() { "missing" | "stale" => s.push_str(&format!(" · NEEDS INSTALL: {}", x.why)), "ok" => s.push_str(&format!(" · {} is installed", x.deps)), _ => {} }
        if !x.install.is_empty() { s.push_str(&format!(" · install: {}", x.install)); }
        if x.add.is_empty() { s.push_str(" · no add / remove command (edit the manifest)"); }
        s.push('\n');
    }
    s
}

/// What tern_packages does: a text to answer, or a command to run in a visible terminal tab.
#[derive(Debug, PartialEq)]
pub enum ToolAns { Text(String), Run { title: String, cmd: String } }
/// tern_packages (the window's and a machine's with no window): `op` list / install / add / remove / outdated, with
/// `packages` (names, versions allowed), `dev`, and `manager` (its id; default: the project's first that can).
pub fn tool(root: &str, a: &Value) -> Result<ToolAns, String> {
    let ms = detect_any(root)?;
    let op = a["op"].as_str().unwrap_or("list");
    if op == "list" { return Ok(ToolAns::Text(text(&ms))) }
    let want = a["manager"].as_str().filter(|s| !s.is_empty());
    let can = |x: &&Manager| match op { "install" => !x.install.is_empty(), "outdated" => !x.outdated.is_empty(), _ => !x.add.is_empty() };
    let pick = match want { Some(w) => ms.iter().find(|x| x.id == w).ok_or(format!("This project has no {w}: {}", ms.iter().map(|x| x.id.as_str()).collect::<Vec<_>>().join(", ")))?, None => ms.iter().find(|x| op == "install" && x.needs_install()).or_else(|| ms.iter().find(can)).ok_or("No package manager here can do that (tern_packages list shows them)")? };
    let names = a["packages"].as_str().map(str::to_string).or_else(|| a["packages"].as_array().map(|v| v.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))).unwrap_or_default();
    let dev = a["dev"].as_bool().unwrap_or(false);
    let (title, cmd) = match op {
        "install" => (format!("Install dependencies ({})", pick.name), Some(pick.install.clone()).filter(|c| !c.is_empty())),
        "outdated" => (format!("Outdated packages ({})", pick.name), Some(pick.outdated.clone()).filter(|c| !c.is_empty())),
        "add" => (format!("Add {}", names.trim()), pick.add_cmd(&names, dev)),
        "remove" => (format!("Remove {}", names.trim()), pick.remove_cmd(&names)),
        o => return Err(format!("Unknown op {o}: list, install, add, remove or outdated")),
    };
    if (op == "add" || op == "remove") && names.trim().is_empty() { return Err("Give the package names in `packages`".into()) }
    if let Some(n) = bad_name(&names).filter(|_| op == "add" || op == "remove") { return Err(format!("\"{n}\" is not a package name (it would be read as an option)")) }
    let cmd = cmd.ok_or(format!("{} has no command for that{}", pick.name, if pick.id == "maven" || pick.id == "gradle" { ": edit its build file" } else { "" }))?;
    Ok(ToolAns::Run { title: title.chars().take(60).collect(), cmd })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    fn tmp(n: &str) -> std::path::PathBuf { let d = std::env::temp_dir().join(format!("tern-pkg-{n}-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); d }
    fn ids(d: &Path) -> Vec<String> { detect(d).into_iter().map(|m| m.id).collect() }
    fn older(p: &Path) { let t = std::time::SystemTime::now() - std::time::Duration::from_secs(3600); let f = fs::File::options().write(true).open(p).or_else(|_| fs::File::open(p)).unwrap(); let _ = f.set_modified(t); }

    #[test]
    fn the_manager_comes_from_the_lockfile() {
        let d = tmp("lock");
        fs::write(d.join("package.json"), r#"{"dependencies":{"vue":"^3"}}"#).unwrap();
        assert_eq!(ids(&d), vec!["npm"]);
        for (lock, id, add_dev) in [("pnpm-lock.yaml", "pnpm", "pnpm add -D 'vue'"), ("yarn.lock", "yarn", "yarn add -D 'vue'"), ("bun.lockb", "bun", "bun add -d 'vue'"), ("package-lock.json", "npm", "npm install -D 'vue'")] {
            for f in ["pnpm-lock.yaml", "yarn.lock", "bun.lockb", "package-lock.json"] { let _ = fs::remove_file(d.join(f)); }
            fs::write(d.join(lock), "").unwrap();
            let x = detect(&d).remove(0);
            assert_eq!((x.id.as_str(), x.lock.as_str()), (id, lock));
            assert_eq!(x.add_cmd("vue", true).unwrap(), add_dev);
        }
        // the packageManager field without a lockfile
        for f in ["pnpm-lock.yaml", "yarn.lock", "bun.lockb", "package-lock.json"] { let _ = fs::remove_file(d.join(f)); }
        fs::write(d.join("package.json"), r#"{"packageManager":"pnpm@9.1.0","dependencies":{"a":"1"}}"#).unwrap();
        assert_eq!(ids(&d), vec!["pnpm"]);
        // Python: uv, Poetry, Pipenv, pip
        let p = tmp("py");
        fs::write(p.join("pyproject.toml"), "[project]\nname = \"x\"\n").unwrap(); fs::write(p.join("uv.lock"), "").unwrap();
        let x = detect(&p).remove(0); assert_eq!((x.id.as_str(), x.install.as_str()), ("uv", "uv sync")); assert_eq!(x.add_cmd("requests", true).unwrap(), "uv add --dev 'requests'");
        fs::remove_file(p.join("uv.lock")).unwrap(); fs::write(p.join("pyproject.toml"), "[tool.poetry]\nname = \"x\"\n").unwrap();
        let x = detect(&p).remove(0); assert_eq!(x.id, "poetry"); assert_eq!(x.add_cmd("black", true).unwrap(), "poetry add --group dev 'black'"); assert_eq!(x.state, "missing");
        fs::remove_file(p.join("pyproject.toml")).unwrap(); fs::write(p.join("Pipfile"), "").unwrap();
        assert_eq!(ids(&p), vec!["pipenv"]);
        fs::remove_file(p.join("Pipfile")).unwrap(); fs::write(p.join("requirements.txt"), "flask\n").unwrap();
        let x = detect(&p).remove(0);
        assert_eq!(x.id, "pip"); assert_eq!(x.install, "python3 -m venv .venv && .venv/bin/pip install -r requirements.txt", "into a virtualenv of the project, never the system's");
        assert_eq!(x.state, "missing");
        // the others
        let o = tmp("other");
        for f in ["composer.json", "Cargo.toml", "go.mod", "pom.xml", "Gemfile"] { fs::write(o.join(f), if f == "composer.json" { r#"{"require":{"php":">=8.2","laravel/framework":"^11"}}"# } else { "" }).unwrap(); }
        assert_eq!(ids(&o), vec!["composer", "cargo", "go", "maven", "bundler"]);
        let all = detect(&o);
        assert_eq!(all[0].add_cmd("laravel/pint", true).unwrap(), "composer require --dev 'laravel/pint'");
        assert_eq!(all[1].add_cmd("serde", false).unwrap(), "cargo add 'serde'");
        assert_eq!(all[2].remove_cmd("golang.org/x/text").unwrap(), "go get 'golang.org/x/text'@none");
        assert!(all[3].add_cmd("junit", false).is_none(), "Maven has no add command");
        assert_eq!(all[4].add_cmd("rails", true).unwrap(), "bundle add 'rails' --group development");
        // names are quoted for the shell
        assert_eq!(all[1].add_cmd("serde; rm ~", false).unwrap(), "cargo add 'serde;' 'rm' '~'");
        // every spec in single quotes (zsh's EXTENDED_GLOB reads ^, EQUALS a leading =), embedded quotes escaped
        assert_eq!(all[1].add_cmd("lodash@^4 =x it's", false).unwrap(), "cargo add 'lodash@^4' '=x' 'it'\\''s'");
        // a name that would be an option of the manager is refused
        assert!(all[1].add_cmd("--registry=https://evil serde", false).is_none() && all[1].remove_cmd("-rf", ).is_none());
    }

    #[test]
    fn missing_or_older_than_the_lockfile_needs_an_install() {
        let d = tmp("stale");
        fs::write(d.join("package.json"), r#"{"devDependencies":{"vite":"5"}}"#).unwrap(); fs::write(d.join("package-lock.json"), "{}").unwrap();
        let x = detect(&d).remove(0);
        assert_eq!((x.state.as_str(), x.why.as_str()), ("missing", "node_modules is missing")); assert!(x.needs_install());
        fs::create_dir_all(d.join("node_modules")).unwrap(); fs::write(d.join("node_modules/.package-lock.json"), "{}").unwrap();
        let x = detect(&d).remove(0); assert_eq!(x.state, "ok"); assert!(!x.needs_install());
        // the install is older than the lockfile
        older(&d.join("node_modules/.package-lock.json")); older(&d.join("node_modules"));
        let x = detect(&d).remove(0);
        assert_eq!((x.state.as_str(), x.why.as_str()), ("stale", "package-lock.json changed since node_modules was installed"));
        let sig = x.sig.clone();
        assert_eq!(detect(&d).remove(0).sig, sig, "the same signature until the lockfile changes (a dismissed bar stays away)");
        // no dependencies at all: nothing to install
        let e = tmp("nodeps"); fs::write(e.join("package.json"), r#"{"scripts":{"x":"echo"}}"#).unwrap();
        assert_eq!(detect(&e).remove(0).state, "");
        // Composer with only PHP required: nothing to install; with a package: vendor is checked
        let c = tmp("comp"); fs::write(c.join("composer.json"), r#"{"require":{"php":"^8.2","ext-json":"*"}}"#).unwrap();
        assert_eq!(detect(&c).remove(0).state, "");
        fs::write(c.join("composer.json"), r#"{"require":{"guzzlehttp/guzzle":"^7"}}"#).unwrap(); fs::write(c.join("composer.lock"), "{}").unwrap();
        assert_eq!(detect(&c).remove(0).state, "missing");
        fs::create_dir_all(c.join("vendor/composer")).unwrap(); fs::write(c.join("vendor/composer/installed.json"), "{}").unwrap();
        assert_eq!(detect(&c).remove(0).state, "ok");
        // a pip project with its .venv
        let p = tmp("venv"); fs::write(p.join("requirements.txt"), "flask\n").unwrap();
        fs::create_dir_all(p.join(".venv/bin")).unwrap(); fs::create_dir_all(p.join(".venv/lib/python3.12/site-packages")).unwrap(); fs::write(p.join(".venv/pyvenv.cfg"), "version = 3.12.1\n").unwrap(); fs::write(p.join(".venv/bin/python"), "").unwrap();
        let x = detect(&p).remove(0);
        assert_eq!(x.install, ".venv/bin/pip install -r requirements.txt"); assert_eq!(x.add_cmd("requests", false).unwrap(), ".venv/bin/pip install 'requests'"); assert_eq!(x.state, "ok");
    }

    #[test]
    fn claudes_tool_picks_the_command() {
        let d = tmp("tool");
        fs::write(d.join("package.json"), r#"{"dependencies":{"a":"1"}}"#).unwrap(); fs::write(d.join("yarn.lock"), "").unwrap(); fs::write(d.join("Cargo.toml"), "").unwrap();
        let r = d.to_string_lossy().to_string();
        let run = |a: Value| tool(&r, &a).unwrap();
        assert_eq!(run(serde_json::json!({"op": "install"})), ToolAns::Run { title: "Install dependencies (Yarn)".into(), cmd: "yarn install".into() });
        assert_eq!(run(serde_json::json!({"op": "add", "packages": ["lodash", "zod@3"], "dev": true})), ToolAns::Run { title: "Add lodash zod@3".into(), cmd: "yarn add -D 'lodash' 'zod@3'".into() });
        assert_eq!(run(serde_json::json!({"op": "add", "packages": "anyhow", "manager": "cargo"})), ToolAns::Run { title: "Add anyhow".into(), cmd: "cargo add 'anyhow'".into() });
        assert_eq!(run(serde_json::json!({"op": "outdated", "manager": "cargo"})), ToolAns::Run { title: "Outdated packages (Cargo)".into(), cmd: "cargo update --dry-run".into() });
        assert!(matches!(run(serde_json::json!({})), ToolAns::Text(t) if t.contains("Yarn (id yarn)") && t.contains("NEEDS INSTALL")));
        assert!(tool(&r, &serde_json::json!({"op": "add"})).is_err());
        assert!(tool(&r, &serde_json::json!({"op": "add", "packages": ["--global", "x"]})).unwrap_err().contains("not a package name"));
        assert!(tool(&r, &serde_json::json!({"op": "add", "packages": "x", "manager": "composer"})).unwrap_err().contains("no composer"));
    }
}
