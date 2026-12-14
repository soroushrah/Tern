//! Tern's own list of language helpers (language servers): for each language, which server, how Tern sets it up, and
//! what it needs to run. Written for Tern from what mason-registry (Apache-2.0) and the servers' own docs say; none
//! of mason's files are copied. Everything here runs where the project is (this Mac, a Tern Server, a codespace):
//! looking for a server (Tern's folder first, then the project's own copy, then the login shell's PATH, read once),
//! checking its runtime ("Node 18 or newer is needed for Intelephense"), and installing it into Tern's folder
//! (~/.tern/servers) with visible steps: never system-wide, never with sudo; downloads are checked against their
//! SHA-256. The window shows the steps and asks this machine (or the other one, host ops `lsp_install*`).
use serde_json::{json, Value};
use sha2::Digest;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};

/// How a server is set up.
#[derive(Clone, Copy, Debug)]
pub enum Install {
    /// npm packages, into Tern's folder (`npm install --prefix ~/.tern/servers`)
    Npm(&'static [&'static str]),
    /// a Python package, into a virtualenv of its own in Tern's folder
    Pip(&'static str),
    /// `go install <module>@latest`, its program into Tern's folder (GOBIN)
    Go(&'static str),
    /// `composer global require <package>`, with Tern's folder as Composer's home
    Composer(&'static str),
    /// a rustup component (the user's own toolchain), else a download
    Rustup(&'static str, &'static [Asset]),
    /// a release file for this system, checked against its SHA-256 and unpacked into Tern's folder
    Download(&'static [Asset]),
    /// Tern cannot set it up: what to do
    Manual(&'static str),
}
/// One release file: for which system (`macos` / `linux`, `aarch64` / `x86_64`, "" for any), where, its SHA-256,
/// how it is packed, and where the program is inside.
#[derive(Clone, Copy, Debug)]
pub struct Asset { pub os: &'static str, pub arch: &'static str, pub url: &'static str, pub sha256: &'static str, pub pack: Pack, pub bin: &'static str }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Pack { Gz, Zip, TarGz }
/// A program a server needs, and the oldest version that works.
#[derive(Clone, Copy, Debug)]
pub struct Runtime { pub cmd: &'static str, pub name: &'static str, pub min: (u32, u32), pub url: &'static str }
pub const NODE: Runtime = Runtime { cmd: "node", name: "Node", min: (18, 0), url: "https://nodejs.org" };
pub const PYTHON: Runtime = Runtime { cmd: "python3", name: "Python", min: (3, 8), url: "https://www.python.org/downloads/" };
pub const GO: Runtime = Runtime { cmd: "go", name: "Go", min: (1, 21), url: "https://go.dev/dl/" };
pub const PHP: Runtime = Runtime { cmd: "php", name: "PHP", min: (8, 2), url: "https://www.php.net/downloads" };
pub const JAVA: Runtime = Runtime { cmd: "java", name: "JDK", min: (21, 0), url: "https://adoptium.net" };

/// A language's helper.
#[derive(Clone, Copy, Debug)]
pub struct Recipe {
    /// the server group (one server per project and group): also its key in Settings
    pub group: &'static str,
    /// the language(s), as Settings → Language servers names them
    pub language: &'static str,
    /// the server's name
    pub label: &'static str,
    /// the programs that are this server, the preferred first, with their arguments
    pub bins: &'static [(&'static str, &'static [&'static str])],
    pub install: Install,
    pub runtime: Option<Runtime>,
    /// about its memory (shown in Settings)
    pub note: &'static str,
}

const RA: &[Asset] = &[
    Asset { os: "macos", arch: "aarch64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-aarch64-apple-darwin.gz", sha256: "ee92f8dc78d46b0e8929d18da8184f40f6e839c009a7bc1b64a3d4ad00ee9e4f", pack: Pack::Gz, bin: "rust-analyzer" },
    Asset { os: "macos", arch: "x86_64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-x86_64-apple-darwin.gz", sha256: "558f50537c3852ca9f911c08fbc9252def05aedfa45f9c0ad641e93b4eab04db", pack: Pack::Gz, bin: "rust-analyzer" },
    Asset { os: "linux", arch: "aarch64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-aarch64-unknown-linux-gnu.gz", sha256: "f09f3e77c07f928b9dc8d56589fb33104f8fe0a4c2a7ea8cf3984d33f3f34058", pack: Pack::Gz, bin: "rust-analyzer" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/rust-lang/rust-analyzer/releases/download/2026-12-14/rust-analyzer-x86_64-unknown-linux-gnu.gz", sha256: "44c2436c03cc11c5d937bcb6724f7af28ee82912bc8dfd40d93d552b4f683584", pack: Pack::Gz, bin: "rust-analyzer" },
];
const CLANGD: &[Asset] = &[
    Asset { os: "macos", arch: "", url: "https://github.com/clangd/clangd/releases/download/23.1.0/clangd-mac-23.1.0.zip", sha256: "1082e6638223b785ca2daf0939f13afcd0bb95c84ee9a4bbaff4745365159253", pack: Pack::Zip, bin: "clangd_23.1.0/bin/clangd" },
    Asset { os: "linux", arch: "x86_64", url: "https://github.com/clangd/clangd/releases/download/23.1.0/clangd-linux-23.1.0.zip", sha256: "e53b1a96196095faedb7642cf64964f7fb9ad4a0c1f00dd2c172a3d9dcbafdfd", pack: Pack::Zip, bin: "clangd_23.1.0/bin/clangd" },
];
const JDTLS: &[Asset] = &[
    Asset { os: "", arch: "", url: "https://download.eclipse.org/jdtls/milestones/1.64.0/jdt-language-server-1.64.0-202612071418.tar.gz", sha256: "3621cbc4649c676873676bfde8bcf07bf3ed08da19e04bd98ab8aff5debdf6fd", pack: Pack::TarGz, bin: "plugins" },
];

/// The list. The first recipe of a group is its server.
pub const RECIPES: &[Recipe] = &[
    Recipe { group: "php", language: "PHP", label: "Intelephense", bins: &[("intelephense", &["--stdio"])], install: Install::Npm(&["intelephense@^1"]), runtime: Some(NODE), note: "about 0.4–0.8 GB with vendor/" },
    Recipe { group: "laravel", language: "Laravel (with PHP's)", label: "Laravel LSP", bins: &[("laravel-lsp", &[])], install: Install::Composer("laravel/lsp"), runtime: Some(PHP), note: "under 0.5 GB; only in projects with artisan" },
    Recipe { group: "ts", language: "TypeScript / JavaScript", label: "vtsls", bins: &[("vtsls", &["--stdio"]), ("typescript-language-server", &["--stdio"])], install: Install::Npm(&["@vtsls/language-server@^0.2", "typescript@^5"]), runtime: Some(NODE), note: "0.5–1.5 GB on large projects" },
    Recipe { group: "vue", language: "Vue", label: "Vue language server", bins: &[("vue-language-server", &["--stdio"])], install: Install::Npm(&["@vue/language-server@~2.2", "typescript@^5"]), runtime: Some(NODE), note: "0.3–1 GB" },
    Recipe { group: "svelte", language: "Svelte", label: "Svelte language server", bins: &[("svelteserver", &["--stdio"])], install: Install::Npm(&["svelte-language-server"]), runtime: Some(NODE), note: "0.3–0.8 GB" },
    Recipe { group: "py", language: "Python", label: "basedpyright", bins: &[("basedpyright-langserver", &["--stdio"]), ("pyright-langserver", &["--stdio"])], install: Install::Pip("basedpyright"), runtime: Some(PYTHON), note: "0.5–1.5 GB; checks open files only" },
    Recipe { group: "go", language: "Go", label: "gopls", bins: &[("gopls", &[])], install: Install::Go("golang.org/x/tools/gopls"), runtime: Some(GO), note: "0.2–0.5 GB" },
    Recipe { group: "rs", language: "Rust", label: "rust-analyzer", bins: &[("rust-analyzer", &[])], install: Install::Rustup("rust-analyzer", RA), runtime: None, note: "the heaviest: 1.5–3 GB on a medium workspace, more on big ones" },
    Recipe { group: "java", language: "Java", label: "Eclipse JDT LS", bins: &[("jdtls", &[])], install: Install::Download(JDTLS), runtime: Some(JAVA), note: "0.8–1.5 GB (Java's own memory limit 1 GB)" },
    Recipe { group: "kt", language: "Kotlin", label: "Kotlin LSP", bins: &[("kotlin-lsp", &["--stdio"]), ("kotlin-language-server", &[])], install: Install::Manual("Install JetBrains' Kotlin LSP (brew install JetBrains/utils/kotlin-lsp), then open the file again"), runtime: None, note: "IDE-class memory (GBs)" },
    Recipe { group: "c", language: "C / C++ / Objective-C", label: "clangd", bins: &[("clangd", &[])], install: Install::Download(CLANGD), runtime: None, note: "0.2–1 GB with its index" },
    Recipe { group: "css", language: "CSS / SCSS / Less", label: "CSS language server", bins: &[("vscode-css-language-server", &["--stdio"])], install: Install::Npm(&["vscode-langservers-extracted@^4"]), runtime: Some(NODE), note: "under 0.1 GB" },
    Recipe { group: "html", language: "HTML", label: "HTML language server", bins: &[("vscode-html-language-server", &["--stdio"])], install: Install::Npm(&["vscode-langservers-extracted@^4"]), runtime: Some(NODE), note: "under 0.1 GB" },
    Recipe { group: "json", language: "JSON", label: "JSON language server", bins: &[("vscode-json-language-server", &["--stdio"])], install: Install::Npm(&["vscode-langservers-extracted@^4"]), runtime: Some(NODE), note: "under 0.1 GB" },
    Recipe { group: "yaml", language: "YAML", label: "YAML language server", bins: &[("yaml-language-server", &["--stdio"])], install: Install::Npm(&["yaml-language-server@^1"]), runtime: Some(NODE), note: "under 0.2 GB" },
    Recipe { group: "sh", language: "Bash / Shell", label: "Bash language server", bins: &[("bash-language-server", &["start"])], install: Install::Npm(&["bash-language-server@^5"]), runtime: Some(NODE), note: "under 0.1 GB" },
];
/// (0.8.5) A helper whose set-up downloads a lot: asked first ("Set up C/C++ support? Downloads clangd (about 100
/// MB)"), never started by itself on opening a file; the small npm and Composer ones still are. What it downloads.
pub fn big_download(group: &str) -> Option<&'static str> {
    Some(match group_of_lang(group) {
        "c" => "clangd (about 100 MB)", "java" => "Eclipse JDT LS (about 50 MB)", "rs" => "rust-analyzer (about 15 MB)",
        "py" => "basedpyright with its own Node (about 40 MB)", "go" => "gopls (built with Go, about 20 MB of downloads)",
        _ => return None,
    })
}
pub fn recipe(group: &str) -> Option<&'static Recipe> { RECIPES.iter().find(|r| r.group == group) }
/// The group of an older name for it (`tsx`, `js` are the TypeScript server's).
pub fn group_of_lang(lang: &str) -> &str { match lang { "tsx" | "js" | "jsx" => "ts", g => g } }

/// A file's language for its server: (the language id servers know, the group), by its name.
pub fn lang_of(path: &str) -> Option<(&'static str, &'static str)> {
    let n = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    if n.ends_with(".blade.php") { return Some(("blade", "laravel")) }
    let ext = n.rsplit_once('.').map(|x| x.1).unwrap_or("");
    Some(match ext {
        "php" | "phtml" => ("php", "php"),
        "ts" | "mts" | "cts" => ("typescript", "ts"), "tsx" => ("typescriptreact", "ts"), "js" | "mjs" | "cjs" => ("javascript", "ts"), "jsx" => ("javascriptreact", "ts"),
        "vue" => ("vue", "vue"), "svelte" => ("svelte", "svelte"), "py" | "pyi" => ("python", "py"), "rs" => ("rust", "rs"), "go" => ("go", "go"),
        "java" => ("java", "java"), "kt" | "kts" => ("kotlin", "kt"),
        "c" | "h" => ("c", "c"), "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" => ("cpp", "c"), "m" => ("objective-c", "c"), "mm" => ("objective-cpp", "c"),
        "css" => ("css", "css"), "scss" => ("scss", "css"), "less" => ("less", "css"), "html" | "htm" => ("html", "html"),
        "json" => ("json", "json"), "jsonc" => ("jsonc", "json"), "yml" | "yaml" => ("yaml", "yaml"), "sh" | "bash" | "zsh" => ("shellscript", "sh"),
        _ => return None,
    })
}
/// Servers a project gets in addition to the file's own: Laravel LSP for PHP and Blade files when `artisan` is there.
pub fn extra_groups(root: &str, path: &str) -> Vec<&'static str> {
    let is_php = path.ends_with(".php");
    if is_php && !path.ends_with(".blade.php") && Path::new(root).join("artisan").is_file() { vec!["laravel"] } else { vec![] }
}

// ---------------------------------------------------------------------------------------------------- places
pub fn home() -> String { std::env::var("HOME").unwrap_or_default() }
/// Tern's folder for servers (tests: their own, through TERN_SERVERS_DIR).
pub fn servers_dir() -> PathBuf { std::env::var("TERN_SERVERS_DIR").map(PathBuf::from).unwrap_or_else(|_| PathBuf::from(home()).join(".tern/servers")) }
/// The login shell's PATH, read once (an app started from the Dock or a service has a bare one: node from nvm, brew,
/// asdf would not be found), with Tern's usual places in front.
pub fn login_path() -> String {
    static P: OnceLock<String> = OnceLock::new();
    P.get_or_init(|| {
        let full = crate::backend::extras::full_path();
        if cfg!(test) || std::env::var("TERN_NO_ENGINE").is_ok() { return full }
        let raw = Command::new(super::fsx::login_shell()).args(["-lc", "printf '\\n__TERN_PATH__%s\\n' \"$PATH\""]).stdin(Stdio::null()).stderr(Stdio::null()).output().map(|o| String::from_utf8_lossy(&o.stdout).to_string()).unwrap_or_default();
        let shell = raw.lines().find_map(|l| l.strip_prefix("__TERN_PATH__")).unwrap_or("").to_string();
        if shell.is_empty() { return full }
        let mut seen = std::collections::HashSet::new();
        full.split(':').chain(shell.split(':')).filter(|d| !d.is_empty() && seen.insert(d.to_string())).collect::<Vec<_>>().join(":")
    }).clone()
}
fn on_path(path_env: &str, bin: &str) -> Option<PathBuf> { path_env.split(':').map(|d| Path::new(d).join(bin)).find(|p| p.is_file()) }
/// Where Tern's own install of a recipe puts each of its programs.
fn tern_bins(r: &Recipe, dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    for (b, _) in r.bins {
        v.push(dir.join("node_modules/.bin").join(b));
        v.push(dir.join("py").join(r.group).join("bin").join(b));
        v.push(dir.join("go/bin").join(b));
        v.push(dir.join("composer/vendor/bin").join(b));
        v.push(dir.join(r.group).join(b));
    }
    v
}

/// What starts a server: the program, its arguments, its initialization options, its settings (answers to
/// `workspace/configuration`), and its environment.
#[derive(Clone, Debug, Default)]
pub struct Start { pub bin: PathBuf, pub args: Vec<String>, pub init: Option<Value>, pub settings: Value, pub env: Vec<(String, String)> }

/// The server of a group for a project, if one is here: Tern's own copy first (what Tern set up), then the
/// project's (node_modules/.bin, vendor/bin), then PATH (an adequate one already installed is used as it is).
/// Err: `not-installed:<label>`, or what is wrong in plain words.
pub fn find(group: &str, root: &str, java_home: &str) -> Result<Start, String> { find_in(group, root, java_home, &servers_dir()) }
pub fn find_in(group: &str, root: &str, java_home: &str, dir: &Path) -> Result<Start, String> {
    let group = group_of_lang(group);
    let r = recipe(group).ok_or_else(|| format!("no language server for {group}"))?;
    if group == "laravel" && !Path::new(root).join("artisan").is_file() { return Err("not-needed: not a Laravel project".into()) }
    // (0.8.5) the project's chosen runtimes (core/runtimes.rs, kept on this machine): their programs first on PATH
    // (Node for the npm-based helpers), its JDK for jdtls, its virtualenv for basedpyright
    let chosen = super::runtimes::chosen(root);
    let dir = dir.to_path_buf(); let path_env = super::runtimes::path_with(root, &login_path());
    if group == "java" { return jdtls(root, &dir, chosen.get("jdk").map(String::as_str).unwrap_or(java_home)) }
    let mut cands: Vec<(PathBuf, &'static [&'static str])> = vec![];
    for (b, args) in r.bins {
        for p in [dir.join("node_modules/.bin").join(b), dir.join("py").join(r.group).join("bin").join(b), dir.join("go/bin").join(b), dir.join("composer/vendor/bin").join(b), dir.join(r.group).join(b)] { cands.push((p, args)); }
        cands.push((Path::new(root).join("node_modules/.bin").join(b), args));
        cands.push((Path::new(root).join("vendor/bin").join(b), args));
    }
    // rust-analyzer of the user's toolchain; clangd of Xcode's tools
    if group == "rs" { if let Ok(o) = Command::new("rustup").args(["which", "rust-analyzer"]).env("PATH", &path_env).stderr(Stdio::null()).output() { let p = String::from_utf8_lossy(&o.stdout).trim().to_string(); if !p.is_empty() { cands.push((PathBuf::from(p), &[])); } } }
    if group == "c" { if let Some(a) = CLANGD.first() { cands.push((dir.join("c").join(a.bin), &[])); } }
    for (b, args) in r.bins { if let Some(p) = on_path(&path_env, b) { cands.push((p, args)); } }
    // Xcode's or the Command Line Tools' clangd (looked at directly: `xcrun` would offer to install the tools)
    if group == "c" && cfg!(target_os = "macos") { for p in ["/Library/Developer/CommandLineTools/usr/bin/clangd", "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/bin/clangd"] { cands.push((PathBuf::from(p), &[])); } }
    let (bin, args) = cands.into_iter().find(|(c, _)| c.is_file()).ok_or_else(|| format!("not-installed:{}", r.label))?;
    let name = bin.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut s = Start { bin, args: args.iter().map(|a| a.to_string()).collect(), ..Default::default() };
    s.env.push(("PATH".into(), path_env));
    match group {
        // the TypeScript server Tern installed, for a project without its own
        "ts" if name == "typescript-language-server" && !Path::new(root).join("node_modules/typescript/lib/tsserver.js").is_file() => {
            let p = dir.join("node_modules/typescript/lib/tsserver.js");
            if p.is_file() { s.init = Some(json!({"tsserver": {"path": p.to_string_lossy()}})); }
        }
        "vue" => {
            let own = Path::new(root).join("node_modules/typescript/lib");
            let tsdk = if own.is_dir() { own } else { dir.join("node_modules/typescript/lib") };
            s.init = Some(json!({"typescript": {"tsdk": tsdk.to_string_lossy()}, "vue": {"hybridMode": false}}));
        }
        "py" => {
            // the project's virtualenv: imports resolve into its packages; only open files are checked (memory)
            let mut py = json!({"analysis": {"diagnosticMode": "openFilesOnly", "autoSearchPaths": true}});
            let picked = chosen.get("python").map(PathBuf::from).and_then(|v| if v.is_dir() { ["bin/python", "bin/python3"].iter().map(|b| v.join(b)).find(|p| p.exists()).map(|i| PyEnv { interpreter: i, venv: v.clone() }) } else { v.parent().and_then(|b| b.parent()).map(|venv| PyEnv { interpreter: v.clone(), venv: venv.to_path_buf() }) });
            if let Some(env) = picked.or_else(|| python_env(Path::new(root), &home())) { py["pythonPath"] = json!(env.interpreter.to_string_lossy()); if let (Some(p), Some(n)) = (env.venv.parent(), env.venv.file_name()) { py["venvPath"] = json!(p.to_string_lossy()); py["venv"] = json!(n.to_string_lossy()); } }
            s.settings = json!({"python": py.clone(), "basedpyright": {"analysis": py["analysis"].clone()}});
        }
        "php" => { s.init = Some(json!({"storagePath": dir.join("intelephense").to_string_lossy(), "clearCache": false})); s.settings = json!({"intelephense": {"files": {"maxSize": 5_000_000}}}); }
        _ => {}
    }
    Ok(s)
}
/// Eclipse JDT LS: Java (the project's JDK, Settings → Editor, else one found here) running its launcher.
fn jdtls(root: &str, dir: &Path, java_home: &str) -> Result<Start, String> {
    let r = recipe("java").unwrap();
    let home_dir = dir.join("java");
    let launcher = std::fs::read_dir(home_dir.join("plugins")).ok().and_then(|rd| rd.flatten().map(|e| e.path()).find(|p| p.file_name().is_some_and(|n| { let n = n.to_string_lossy(); n.starts_with("org.eclipse.equinox.launcher_") && n.ends_with(".jar") })));
    let Some(launcher) = launcher else {
        // one on PATH (brew install jdtls) runs as it is
        if let Some(p) = on_path(&login_path(), "jdtls") { return Ok(Start { bin: p, args: vec!["-data".into(), data_dir(dir, root)], env: vec![("PATH".into(), login_path())], ..Default::default() }) }
        return Err(format!("not-installed:{}", r.label))
    };
    let jdk = java_for(java_home).map_err(|e| e)?;
    let config = match (cfg!(target_os = "macos"), cfg!(target_arch = "aarch64")) { (true, true) => "config_mac_arm", (true, false) => "config_mac", (false, true) => "config_linux_arm", _ => "config_linux" };
    let config = if home_dir.join(config).is_dir() { config } else if cfg!(target_os = "macos") { "config_mac" } else { "config_linux" };
    let args = ["-Declipse.application=org.eclipse.jdt.ls.core.id1", "-Dosgi.bundles.defaultStartLevel=4", "-Declipse.product=org.eclipse.jdt.ls.core.product", "-Xmx1G", "--add-modules=ALL-SYSTEM", "--add-opens", "java.base/java.util=ALL-UNNAMED", "--add-opens", "java.base/java.lang=ALL-UNNAMED", "-jar"]
        .iter().map(|s| s.to_string()).chain([launcher.to_string_lossy().to_string(), "-configuration".into(), home_dir.join(config).to_string_lossy().to_string(), "-data".into(), data_dir(dir, root)]).collect();
    Ok(Start { bin: jdk.join("bin/java"), args, env: vec![("JAVA_HOME".into(), jdk.to_string_lossy().to_string()), ("PATH".into(), login_path())], ..Default::default() })
}
/// jdtls's workspace folder for a project (in Tern's folder, one per project).
fn data_dir(dir: &Path, root: &str) -> String { use std::hash::{Hash, Hasher}; let mut h = std::collections::hash_map::DefaultHasher::new(); root.hash(&mut h); dir.join("java-data").join(format!("{:x}", h.finish())).to_string_lossy().to_string() }
/// A JDK new enough for jdtls: the project's (or Settings') when set, else one found here.
pub fn java_for(java_home: &str) -> Result<PathBuf, String> {
    let mac = if cfg!(target_os = "macos") { Command::new("/usr/libexec/java_home").args(["-v", "21+"]).stderr(Stdio::null()).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty()) } else { None };
    let jdk = if !java_home.is_empty() { Some(PathBuf::from(java_home)) } else { crate::core::files::run::detect_java(&home(), &[PathBuf::from("/Applications")], std::env::var("JAVA_HOME").ok(), mac) };
    let need = |found: Option<(u32, u32)>| format!("{} {} or newer is needed for {}{} — Install a JDK ({}) or set its folder in Settings → Editor", JAVA.name, JAVA.min.0, recipe("java").map(|r| r.label).unwrap_or("jdtls"), found.map(|v| format!(" (this one is {})", v.0)).unwrap_or_default(), JAVA.url);
    let Some(jdk) = jdk.filter(|j| j.join("bin/java").is_file()) else { return Err(need(None)) };
    match version_of(&jdk.join("bin/java").to_string_lossy(), &["-version"], &login_path()) { Some(v) if v >= JAVA.min => Ok(jdk), Some(v) => Err(need(Some(v))), None => Ok(jdk) }
}

// ---------------------------------------------------------------------------------------------------- runtimes
/// The first `x.y` in a program's version output (stdout or stderr: `java -version` writes to stderr).
pub fn parse_version(s: &str) -> Option<(u32, u32)> {
    static RE: OnceLock<regex::Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex::Regex::new(r"(\d+)\.(\d+)").unwrap());
    // `java -version`: "openjdk version \"21.0.2\""; older Java: "1.8.0" is 8
    re.captures(s).map(|c| { let (a, b) = (c[1].parse().unwrap_or(0), c[2].parse().unwrap_or(0)); if a == 1 && s.contains("java") || a == 1 && s.contains("jdk") { (b, 0) } else { (a, b) } })
}
fn version_of(cmd: &str, args: &[&str], path_env: &str) -> Option<(u32, u32)> {
    let o = Command::new(cmd).args(args).env("PATH", path_env).stdin(Stdio::null()).output().ok()?;
    parse_version(&format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)))
}
/// Whether a runtime is here and new enough; Err: what to do, in plain words.
/// macOS's stand-ins in /usr/bin (python3, java) that, run without the developer tools or a JDK, open a dialog
/// offering to install them: treated as missing, never run.
fn mac_stub(bin: &Path) -> bool {
    if !cfg!(target_os = "macos") { return false }
    match bin.to_str() {
        Some("/usr/bin/python3") => !Path::new("/Library/Developer/CommandLineTools/usr/bin/python3").exists() && !Path::new("/Applications/Xcode.app").exists(),
        Some("/usr/bin/java") => !Command::new("/usr/libexec/java_home").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success()),
        _ => false,
    }
}
pub fn runtime_ok(rt: &Runtime, for_label: &str, path_env: &str) -> Result<(), String> {
    let args: &[&str] = if rt.cmd == "go" { &["version"] } else if rt.cmd == "java" { &["-version"] } else { &["--version"] };
    let bin = on_path(path_env, rt.cmd).filter(|p| !mac_stub(p)).map(|p| p.to_string_lossy().to_string());
    let v = bin.as_deref().and_then(|b| version_of(b, args, path_env));
    match v {
        Some(v) if v >= rt.min => Ok(()),
        found => Err(format!("{} {}{} or newer is needed for {}{} — Install {} ({})", rt.name, rt.min.0, if rt.min.1 > 0 || rt.name == "Python" { format!(".{}", rt.min.1) } else { String::new() }, for_label,
            found.map(|v| format!(" (this machine has {}.{})", v.0, v.1)).unwrap_or_default(), rt.name, rt.url)),
    }
}

// ---------------------------------------------------------------------------------------------------- Python
/// A project's Python environment: its interpreter and its folder.
#[derive(Clone, Debug, PartialEq)]
pub struct PyEnv { pub interpreter: PathBuf, pub venv: PathBuf }
/// The project's virtualenv, the way VS Code and Zed find it: `.venv` (uv, poetry in-project, `python -m venv`),
/// `venv`, `env`, then Poetry's own folder for the project (pyproject's name).
pub fn python_env(root: &Path, home: &str) -> Option<PyEnv> {
    let interp = |v: &Path| ["bin/python", "bin/python3", "Scripts/python.exe"].iter().map(|b| v.join(b)).find(|p| p.is_file() || p.is_symlink());
    for name in [".venv", "venv", "env", ".env"] {
        let v = root.join(name);
        if v.join("pyvenv.cfg").is_file() || (name != ".env" && v.join("bin").is_dir()) { if let Some(i) = interp(&v) { return Some(PyEnv { interpreter: i, venv: v }) } }
    }
    // Poetry keeps it in its cache: <name>-<hash>-py<version>
    let py = std::fs::read_to_string(root.join("pyproject.toml")).ok()?;
    let doc: toml::Value = toml::from_str(&py).ok()?;
    let name = doc.get("tool").and_then(|t| t.get("poetry")).and_then(|p| p.get("name")).or_else(|| doc.get("project").and_then(|p| p.get("name"))).and_then(|n| n.as_str())?;
    if doc.get("tool").and_then(|t| t.get("poetry")).is_none() { return None }
    let norm: String = name.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    for cache in [Path::new(home).join("Library/Caches/pypoetry/virtualenvs"), Path::new(home).join(".cache/pypoetry/virtualenvs")] {
        let Ok(rd) = std::fs::read_dir(&cache) else { continue };
        let mut found: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with(&format!("{norm}-")))).collect();
        found.sort();
        if let Some(v) = found.pop() { if let Some(i) = interp(&v) { return Some(PyEnv { interpreter: i, venv: v }) } }
    }
    None
}

// ---------------------------------------------------------------------------------------------------- installing
/// An install, as the window shows it: running (with its step), done, or failed (with what to do).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct InstallState { pub group: String, pub label: String, pub state: String, pub step: String, #[serde(default)] pub error: Option<String> }
static JOBS: Mutex<Option<HashMap<String, (InstallState, Arc<std::sync::atomic::AtomicBool>, Option<u32>)>>> = Mutex::new(None);
fn set_job(group: &str, f: impl FnOnce(&mut InstallState)) { if let Some((s, _, _)) = JOBS.lock().unwrap().get_or_insert_with(HashMap::new).get_mut(group) { f(s); } }

/// Start setting up a group's server here (once at a time per group): its steps are read with `install_state`.
pub fn install_start(group: &str) -> Result<InstallState, String> {
    let group = group_of_lang(group).to_string();
    let r = recipe(&group).ok_or_else(|| format!("no language server for {group}"))?;
    let cancel = Arc::new(std::sync::atomic::AtomicBool::new(false));
    {
        let mut g = JOBS.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new);
        if let Some((s, _, _)) = m.get(&group).filter(|x| x.0.state == "running") { return Ok(s.clone()) }
        m.insert(group.clone(), (InstallState { group: group.clone(), label: r.label.into(), state: "running".into(), step: format!("Setting up {}…", r.label), error: None }, cancel.clone(), None));
    }
    let g2 = group.clone();
    std::thread::Builder::new().name("tern-lsp-install".into()).spawn(move || {
        let dir = servers_dir();
        let res = install(r, &dir, &login_path(), &cancel, &|step| set_job(&g2, |s| s.step = step.to_string()));
        set_job(&g2, |s| match res { Ok(_) => { s.state = "done".into(); s.step = format!("{} is set up", s.label); } Err(e) => { s.state = "failed".into(); s.error = Some(e); } });
    }).map_err(|e| e.to_string())?;
    Ok(install_state(&group))
}
pub fn install_state(group: &str) -> InstallState {
    let group = group_of_lang(group);
    JOBS.lock().unwrap().get_or_insert_with(HashMap::new).get(group).map(|x| x.0.clone()).unwrap_or(InstallState { group: group.into(), label: recipe(group).map(|r| r.label).unwrap_or("").into(), state: "none".into(), step: String::new(), error: None })
}
pub fn install_cancel(group: &str) { if let Some((_, c, _)) = JOBS.lock().unwrap().get_or_insert_with(HashMap::new).get(group_of_lang(group)) { c.store(true, std::sync::atomic::Ordering::Relaxed); } }

/// A command's run, its output kept for the error; stopped when cancelled.
fn run(cmd: &str, args: &[&str], cwd: &Path, env: &[(&str, String)], cancel: &std::sync::atomic::AtomicBool) -> Result<String, String> {
    let mut c = Command::new(cmd); c.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (k, v) in env { c.env(k, v); }
    let mut child = c.spawn().map_err(|e| format!("{cmd}: {e}"))?;
    let (mut out, mut err) = (child.stdout.take(), child.stderr.take());
    let t = std::thread::spawn(move || { let mut s = String::new(); let mut e = String::new(); if let Some(o) = out.as_mut() { let _ = std::io::Read::read_to_string(o, &mut s); } if let Some(x) = err.as_mut() { let _ = std::io::Read::read_to_string(x, &mut e); } (s, e) });
    let status = loop {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) { let _ = child.kill(); let _ = child.wait(); return Err("Cancelled".into()) }
        match child.try_wait() { Ok(Some(s)) => break s, Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)), Err(e) => return Err(e.to_string()) }
    };
    let (o, e) = t.join().unwrap_or_default();
    if status.success() { Ok(o) } else { Err(format!("{cmd} {}: {}", args.join(" "), tail(&format!("{o}\n{e}"), 400))) }
}
fn tail(s: &str, n: usize) -> String { let t = s.trim(); let k = t.char_indices().rev().nth(n).map(|x| x.0).unwrap_or(0); t[k..].to_string() }
/// This system, as release files name it.
pub fn system() -> (&'static str, &'static str) { (if cfg!(target_os = "macos") { "macos" } else { "linux" }, if cfg!(target_arch = "aarch64") { "aarch64" } else { "x86_64" }) }

/// Set up a recipe's server in `dir` (Tern's folder), with `path_env` as PATH. The program set up.
pub fn install(r: &Recipe, dir: &Path, path_env: &str, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<PathBuf, String> {
    if let Some(rt) = &r.runtime { if r.group != "java" { runtime_ok(rt, r.label, path_env)?; } }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let env = [("PATH", path_env.to_string())];
    let found = |dir: &Path| tern_bins(r, dir).into_iter().find(|p| p.is_file());
    match r.install {
        Install::Npm(pkgs) => {
            step(&format!("Installing {} with npm…", r.label));
            let npm = on_path(path_env, "npm").ok_or_else(|| format!("npm is needed for {} — Install Node ({})", r.label, NODE.url))?;
            let d = dir.to_string_lossy().to_string();
            let mut args = vec!["install", "--prefix", d.as_str(), "--no-audit", "--no-fund", "--loglevel=error"]; args.extend(pkgs.iter().copied());
            run(&npm.to_string_lossy(), &args, dir, &env, cancel)?;
        }
        Install::Pip(pkg) => {
            step(&format!("Installing {} with pip…", r.label));
            let venv = dir.join("py").join(r.group);
            let py = on_path(path_env, "python3").filter(|p| !mac_stub(p)).ok_or_else(|| format!("Python 3 is needed for {} — Install Python ({})", r.label, PYTHON.url))?;
            run(&py.to_string_lossy(), &["-m", "venv", &venv.to_string_lossy()], dir, &env, cancel)?;
            run(&venv.join("bin/python").to_string_lossy(), &["-m", "pip", "install", "--disable-pip-version-check", "-q", "--upgrade", pkg], dir, &env, cancel)?;
        }
        Install::Go(module) => {
            step(&format!("Installing {} with go install…", r.label));
            let go = on_path(path_env, "go").ok_or_else(|| format!("Go is needed for {} — Install Go ({})", r.label, GO.url))?;
            run(&go.to_string_lossy(), &["install", &format!("{module}@latest")], dir, &[("PATH", path_env.to_string()), ("GOBIN", dir.join("go/bin").to_string_lossy().to_string())], cancel)?;
        }
        Install::Composer(pkg) => {
            step(&format!("Installing {} with Composer…", r.label));
            let c = on_path(path_env, "composer").ok_or_else(|| format!("Composer is needed for {} — Install Composer (https://getcomposer.org)", r.label))?;
            run(&c.to_string_lossy(), &["global", "require", "--no-interaction", "--no-progress", pkg], dir, &[("PATH", path_env.to_string()), ("COMPOSER_HOME", dir.join("composer").to_string_lossy().to_string())], cancel)?;
        }
        Install::Rustup(component, assets) => {
            match on_path(path_env, "rustup") {
                Some(rustup) => { step(&format!("Adding {component} to your Rust toolchain…")); run(&rustup.to_string_lossy(), &["component", "add", component], dir, &env, cancel)?; return Ok(rustup) }
                None => { download(r, assets, dir, cancel, step)?; }
            }
        }
        Install::Download(assets) => { download(r, assets, dir, cancel, step)?; }
        Install::Manual(what) => return Err(what.to_string()),
    }
    if r.group == "java" { return Ok(dir.join("java/plugins")) }
    found(dir).ok_or_else(|| format!("{} was installed, but its program ({}) is not where it should be", r.label, r.bins.first().map(|b| b.0).unwrap_or("")))
}
/// A release file for this system: fetched (curl, retried), checked against its SHA-256, unpacked into Tern's folder
/// (`<dir>/<group>/`), its program made runnable. A file that does not match is deleted, never run.
fn download(r: &Recipe, assets: &[Asset], dir: &Path, cancel: &std::sync::atomic::AtomicBool, step: &dyn Fn(&str)) -> Result<(), String> {
    let (os, arch) = system();
    let a = assets.iter().find(|a| (a.os.is_empty() || a.os == os) && (a.arch.is_empty() || a.arch == arch)).ok_or_else(|| format!("{} has no release for this system ({os} {arch}): install it yourself and Tern uses it", r.label))?;
    let dest = dir.join(r.group); let tmp = dir.join(format!(".{}-download", r.group));
    let _ = std::fs::remove_file(&tmp);
    step(&format!("Downloading {}…", r.label));
    let curl = if Path::new("/usr/bin/curl").is_file() { "/usr/bin/curl".to_string() } else { "curl".to_string() };
    run(&curl, &["-fsSL", "--retry", "3", "--retry-delay", "2", "-o", &tmp.to_string_lossy(), a.url], dir, &[("PATH", login_path())], cancel)?;
    step(&format!("Checking {}…", r.label));
    let bytes = std::fs::read(&tmp).map_err(|e| e.to_string())?;
    let got = hex::encode(sha2::Sha256::digest(&bytes));
    if !got.eq_ignore_ascii_case(a.sha256) { let _ = std::fs::remove_file(&tmp); return Err(format!("The download of {} did not match its checksum: not installed (try again later)", r.label)) }
    step(&format!("Unpacking {}…", r.label));
    let _ = std::fs::remove_dir_all(&dest); std::fs::create_dir_all(&dest).map_err(|e| e.to_string())?;
    let res = match a.pack {
        Pack::Gz => { let mut d = flate2::read::GzDecoder::new(&bytes[..]); let mut out = vec![]; std::io::Read::read_to_end(&mut d, &mut out).map_err(|e| e.to_string())?; std::fs::write(dest.join(a.bin), out).map_err(|e| e.to_string()) }
        Pack::Zip => unzip(&bytes, &dest),
        Pack::TarGz => run("tar", &["-xzf", &tmp.to_string_lossy(), "-C", &dest.to_string_lossy()], dir, &[("PATH", login_path())], cancel).map(|_| ()),
    };
    let _ = std::fs::remove_file(&tmp);
    res?;
    let bin = dest.join(a.bin);
    if bin.is_file() { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)); }
    Ok(())
}
fn unzip(bytes: &[u8], dest: &Path) -> Result<(), String> {
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    for i in 0..z.len() {
        let mut f = z.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = f.enclosed_name() else { continue };
        let out = dest.join(rel);
        if f.is_dir() { let _ = std::fs::create_dir_all(&out); continue }
        if let Some(p) = out.parent() { let _ = std::fs::create_dir_all(p); }
        let mut w = std::fs::File::create(&out).map_err(|e| e.to_string())?;
        std::io::copy(&mut f, &mut w).map_err(|e| e.to_string())?;
        if let Some(m) = f.unix_mode() { use std::os::unix::fs::PermissionsExt; let _ = std::fs::set_permissions(&out, std::fs::Permissions::from_mode(m & 0o777)); }
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------------- memory
/// The memory a process uses (its resident size, in KB), as `ps` says.
pub fn rss_kb(pid: u32) -> Option<u64> {
    let o = Command::new("ps").args(["-o", "rss=", "-p", &pid.to_string()]).output().ok()?;
    String::from_utf8_lossy(&o.stdout).trim().parse().ok()
}
/// "612 MB", "1.4 GB".
pub fn mem_text(kb: u64) -> String { if kb >= 1024 * 1024 { format!("{:.1} GB", kb as f64 / 1048576.0) } else { format!("{} MB", (kb + 512) / 1024) } }

/// For Settings → Language servers on any machine: each recipe, and whether its server is here.
pub fn report(root: &str, java_home: &str) -> Value {
    Value::Array(RECIPES.iter().map(|r| {
        let f = find(r.group, root, java_home);
        json!({"group": r.group, "language": r.language, "label": r.label, "note": r.note, "found": f.as_ref().ok().map(|s| s.bin.to_string_lossy().to_string()), "missing": f.err(), "install": install_state(r.group)})
    }).collect())
}

/// Settings' list for a project here or on another machine (that machine looks; an older Tern there is asked for its
/// four servers the old way). Waits.
pub fn report_any(root: &str, java_home: &str) -> Value {
    if !super::remote::is_remote(root) { return report(root, java_home) }
    match super::remote::call(root, "lsp_report", json!({"root": root, "java_home": java_home})) {
        Ok(v) => v,
        Err(e) if e.contains("does not know") => Value::Array(["php", "ts", "py", "rs"].iter().filter_map(|g| recipe(g)).map(|r| {
            let f = super::remote::call(root, "lsp_server", json!({"lang": r.group, "root": root}));
            json!({"group": r.group, "language": r.language, "label": r.label, "note": r.note, "found": f.as_ref().ok().map(|v| v[0].clone()), "missing": f.err(), "install": {"state": "none"}, "old": true})
        }).collect()),
        Err(e) => json!({"error": e}),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Every language Tern highlights with a common server has a recipe; the defaults are the light ones the plan
    /// chose (Intelephense, vtsls, basedpyright, gopls…), with the runtime each needs.
    /// (0.8.5) Opening a file installs a small helper by itself; a big download (clangd ~100 MB, JDT LS ~50 MB,
    /// rust-analyzer ~15 MB…) is asked first (the window's card).
    #[test]
    fn big_helper_downloads_are_asked_first() {
        assert_eq!(big_download("c"), Some("clangd (about 100 MB)"));
        assert!(big_download("java").is_some_and(|w| w.contains("50 MB")) && big_download("rs").is_some_and(|w| w.contains("15 MB")));
        for g in ["php", "ts", "tsx", "vue", "css", "json", "yaml", "sh", "laravel"] { assert!(big_download(g).is_none(), "{g}: small, set up by itself"); }
    }
    #[test]
    fn every_common_language_has_a_recipe() {
        for (f, g, label) in [("a.php", "php", "Intelephense"), ("a.ts", "ts", "vtsls"), ("a.jsx", "ts", "vtsls"), ("a.vue", "vue", "Vue language server"), ("a.py", "py", "basedpyright"), ("a.go", "go", "gopls"),
            ("a.rs", "rs", "rust-analyzer"), ("A.java", "java", "Eclipse JDT LS"), ("a.cpp", "c", "clangd"), ("a.h", "c", "clangd"), ("a.scss", "css", "CSS language server"), ("a.html", "html", "HTML language server"),
            ("a.json", "json", "JSON language server"), ("a.yaml", "yaml", "YAML language server"), ("a.sh", "sh", "Bash language server"), ("v.blade.php", "laravel", "Laravel LSP")] {
            let (_, grp) = lang_of(&format!("/p/{f}")).unwrap_or_else(|| panic!("{f}"));
            assert_eq!(grp, g, "{f}");
            assert_eq!(recipe(grp).unwrap().label, label, "{f}");
        }
        assert_eq!(recipe("php").unwrap().runtime.unwrap().name, "Node");
        assert!(matches!(recipe("py").unwrap().install, Install::Pip("basedpyright")));
        assert!(matches!(recipe("go").unwrap().install, Install::Go(m) if m.ends_with("gopls")));
        // downloads are pinned and checked
        for r in RECIPES { if let Install::Download(a) | Install::Rustup(_, a) = r.install { for x in a { assert_eq!(x.sha256.len(), 64, "{}", x.url); assert!(x.url.starts_with("https://")); } } }
        // Laravel LSP joins PHP's in a Laravel project only
        let d = std::env::temp_dir().join(format!("tern-recipes-lara-{}", std::process::id())); std::fs::create_dir_all(&d).unwrap();
        let root = d.to_string_lossy().to_string();
        assert!(extra_groups(&root, &format!("{root}/app/A.php")).is_empty());
        std::fs::write(d.join("artisan"), "").unwrap();
        assert_eq!(extra_groups(&root, &format!("{root}/app/A.php")), vec!["laravel"]);
        assert!(find("laravel", "/nowhere", "").unwrap_err().starts_with("not-needed"));
        let _ = std::fs::remove_dir_all(&d);
        assert!(lang_of("/p/notes.txt").is_none());
    }
    /// Versions as programs print them, and the plain message when one is too old or missing.
    #[test]
    fn runtimes_are_checked_with_a_plain_message() {
        assert_eq!(parse_version("v20.11.1"), Some((20, 11)));
        assert_eq!(parse_version("Python 3.12.1"), Some((3, 12)));
        assert_eq!(parse_version("go version go1.22.3 darwin/arm64"), Some((1, 22)));
        assert_eq!(parse_version("openjdk version \"21.0.2\" 2024-01-16"), Some((21, 0)));
        assert_eq!(parse_version("java version \"1.8.0_351\""), Some((8, 0)));
        assert_eq!(parse_version("PHP 8.3.4 (cli)"), Some((8, 3)));
        // a fake old node on a PATH of its own
        let d = std::env::temp_dir().join(format!("tern-recipes-rt-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d); std::fs::create_dir_all(&d).unwrap();
        let node = d.join("node"); std::fs::write(&node, "#!/bin/sh\necho v16.20.0\n").unwrap();
        use std::os::unix::fs::PermissionsExt; std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
        let p = format!("{}:/usr/bin:/bin", d.to_string_lossy());
        let e = runtime_ok(&NODE, "Intelephense", &p).unwrap_err();
        assert_eq!(e, "Node 18 or newer is needed for Intelephense (this machine has 16.20) — Install Node (https://nodejs.org)");
        std::fs::write(&node, "#!/bin/sh\necho v22.1.0\n").unwrap();
        assert!(runtime_ok(&NODE, "Intelephense", &p).is_ok());
        let e = runtime_ok(&GO, "gopls", "/nonexistent").unwrap_err();
        assert!(e.starts_with("Go 1.21 or newer is needed for gopls — Install Go"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// The project's virtualenv is found the way VS Code and Zed find it (.venv, venv, Poetry's own folder) and its
    /// interpreter goes to basedpyright.
    #[test]
    fn the_projects_virtualenv_is_found() {
        let d = std::env::temp_dir().join(format!("tern-recipes-venv-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let mk = |p: &Path| { std::fs::create_dir_all(p.join("bin")).unwrap(); std::fs::write(p.join("pyvenv.cfg"), "home = /usr/bin\n").unwrap(); std::fs::write(p.join("bin/python"), "").unwrap(); };
        let (a, b, c, home) = (d.join("uvproj"), d.join("plain"), d.join("poetry"), d.join("home"));
        mk(&a.join(".venv")); mk(&b.join("venv"));
        std::fs::create_dir_all(&c).unwrap(); std::fs::write(c.join("pyproject.toml"), "[tool.poetry]\nname = \"My_App\"\n").unwrap();
        mk(&home.join("Library/Caches/pypoetry/virtualenvs/my-app-AbC123-py3.12"));
        let h = home.to_string_lossy().to_string();
        assert_eq!(python_env(&a, &h).unwrap().interpreter, a.join(".venv/bin/python"));
        assert_eq!(python_env(&b, &h).unwrap().venv, b.join("venv"));
        assert_eq!(python_env(&c, &h).unwrap().venv, home.join("Library/Caches/pypoetry/virtualenvs/my-app-AbC123-py3.12"));
        assert!(python_env(&d.join("none"), &h).is_none());
        // and basedpyright gets it
        let srv = d.join("servers"); std::fs::create_dir_all(srv.join("py/py/bin")).unwrap(); std::fs::write(srv.join("py/py/bin/basedpyright-langserver"), "").unwrap();
        let s = find_in("py", &a.to_string_lossy(), "", &srv).unwrap();
        assert_eq!(s.bin, srv.join("py/py/bin/basedpyright-langserver"));
        assert_eq!(s.settings["python"]["pythonPath"], a.join(".venv/bin/python").to_string_lossy().as_ref());
        assert_eq!(s.settings["basedpyright"]["analysis"]["diagnosticMode"], "openFilesOnly");
        let _ = std::fs::remove_dir_all(&d);
    }
    /// The install flow into a folder of its own: npm (a stand-in npm), a download checked against its SHA-256 (a
    /// file that does not match is never kept), and a runtime that is too old stops it with the plain message.
    #[test]
    fn servers_install_into_terns_folder_and_downloads_are_checked() {
        let d = std::env::temp_dir().join(format!("tern-recipes-inst-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        let (bin, dir) = (d.join("bin"), d.join("servers")); std::fs::create_dir_all(&bin).unwrap();
        use std::os::unix::fs::PermissionsExt;
        let script = |name: &str, body: &str| { let p = bin.join(name); std::fs::write(&p, format!("#!/bin/sh\n{body}\n")).unwrap(); std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap(); };
        script("node", "echo v20.0.0");
        // npm install --prefix <dir> …: makes node_modules/.bin/<bin>, records its arguments
        script("npm", "echo \"$@\" > \"$3/npm-args\"; mkdir -p \"$3/node_modules/.bin\"; printf '#!/bin/sh\\n' > \"$3/node_modules/.bin/yaml-language-server\"; chmod +x \"$3/node_modules/.bin/yaml-language-server\"");
        let path_env = format!("{}:/usr/bin:/bin", bin.to_string_lossy());
        let no = std::sync::atomic::AtomicBool::new(false);
        let steps = Mutex::new(vec![]);
        let r = recipe("yaml").unwrap();
        let got = install(r, &dir, &path_env, &no, &|s| steps.lock().unwrap().push(s.to_string())).unwrap();
        assert_eq!(got, dir.join("node_modules/.bin/yaml-language-server"));
        let args = std::fs::read_to_string(dir.join("npm-args")).unwrap();
        assert!(args.starts_with(&format!("install --prefix {}", dir.to_string_lossy())) && args.contains("yaml-language-server@^1") && !args.contains("-g"), "{args}");
        assert!(steps.lock().unwrap()[0].contains("Installing YAML language server"));
        // a download: the right one is unpacked and runnable; a wrong checksum keeps nothing
        let payload = b"#!/bin/sh\necho ra\n";
        let mut gz = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast()); std::io::Write::write_all(&mut gz, payload).unwrap(); let gz = gz.finish().unwrap();
        let file = d.join("ra.gz"); std::fs::write(&file, &gz).unwrap();
        let url: &'static str = Box::leak(format!("file://{}", file.to_string_lossy()).into_boxed_str());
        let sum: &'static str = Box::leak(hex::encode(sha2::Sha256::digest(&gz)).into_boxed_str());
        let assets: &'static [Asset] = Box::leak(vec![Asset { os: "", arch: "", url, sha256: sum, pack: Pack::Gz, bin: "fake-ra" }].into_boxed_slice());
        let fake = Recipe { group: "fakera", language: "Fake", label: "Fake RA", bins: &[("fake-ra", &[])], install: Install::Download(assets), runtime: None, note: "" };
        let p = install(&fake, &dir, &path_env, &no, &|_| {}).unwrap();
        assert_eq!(p, dir.join("fakera/fake-ra"));
        assert_eq!(std::fs::read(&p).unwrap(), payload);
        assert!(std::fs::metadata(&p).unwrap().permissions().mode() & 0o111 != 0, "runnable");
        let bad: &'static [Asset] = Box::leak(vec![Asset { sha256: "0000000000000000000000000000000000000000000000000000000000000000", ..assets[0] }].into_boxed_slice());
        let _ = std::fs::remove_dir_all(dir.join("fakera"));
        let e = install(&Recipe { install: Install::Download(bad), ..fake }, &dir, &path_env, &no, &|_| {}).unwrap_err();
        assert!(e.contains("did not match its checksum"), "{e}");
        assert!(!dir.join("fakera/fake-ra").exists() && !dir.join(".fakera-download").exists(), "nothing kept");
        // too old a runtime: stopped before anything runs, said plainly
        script("node", "echo v14.0.0");
        let e = install(recipe("php").unwrap(), &dir, &path_env, &no, &|_| {}).unwrap_err();
        assert!(e.starts_with("Node 18 or newer is needed for Intelephense"), "{e}");
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn memory_reads_as_people_say_it() {
        assert_eq!(mem_text(612 * 1024), "612 MB");
        assert_eq!(mem_text(1468006), "1.4 GB");
        assert!(rss_kb(std::process::id()).is_some_and(|k| k > 0));
    }
}
