//! (0.18.2) Which folder of a project an engine works in, and which languages a project has. A repository with an `api/` in PHP and
//! a `web/` in TypeScript has its composer.json and its package.json there, not at its top: the engine, its packages and its
//! environment belong to that folder. The nearest manifest above a file decides, where the project is.
use std::collections::{BTreeMap, HashMap};
use std::path::Path;
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// What marks an engine's folder: first what is there once per workspace (lock files: a package of a workspace has none of its
/// own, and its usages reach the others), then a manifest, then what is only sometimes one.
fn marks(group: &str) -> [&'static [&'static str]; 3] {
    match group {
        "php" | "laravel" => [&["composer.lock", "vendor/autoload.php"], &["composer.json", "artisan"], &[]],
        "py" | "ty" | "ruff" => [&["uv.lock", "poetry.lock", "pdm.lock", "Pipfile.lock", ".venv/pyvenv.cfg", "venv/pyvenv.cfg"], &["pyproject.toml", "setup.py", "setup.cfg", "Pipfile", "manage.py"], &["requirements.txt"]],
        "go" => [&["go.work"], &["go.mod"], &[]],
        "rs" => [&["Cargo.lock"], &["Cargo.toml"], &[]],
        "ts" | "vue" | "svelte" => [&["pnpm-workspace.yaml", "pnpm-lock.yaml", "package-lock.json", "yarn.lock", "bun.lock", "bun.lockb"], &["tsconfig.json", "jsconfig.json", "package.json"], &[]],
        "java" | "kt" => [&["settings.gradle", "settings.gradle.kts", "gradlew", "mvnw"], &["pom.xml", "build.gradle", "build.gradle.kts"], &[]],
        "c" => [&["compile_commands.json", "build/compile_commands.json", ".clangd"], &[], &[]],
        _ => [&[], &[], &[]],
    }
}
/// The folders other people's code is in: a file there belongs to the project that has the folder.
const LIBS: &[&str] = &["vendor", "node_modules", ".venv", "venv", "site-packages"];
/// The folder an engine of `group` works in for a file or folder of the project; the project's own when nothing says otherwise.
pub fn folder_here(group: &str, root: &str, path: &str) -> String {
    let root = root.trim_end_matches('/'); let Some(rel) = path.strip_prefix(&format!("{root}/")) else { return root.into() };
    let mut parts: Vec<&str> = rel.split('/').collect(); parts.pop();
    if let Some(i) = parts.iter().position(|p| LIBS.contains(p)) { parts.truncate(i); }
    let dir = |n: usize| if n == 0 { root.to_string() } else { format!("{root}/{}", parts[..n].join("/")) };
    // (a PHP program that starts with an `index.php` above that folder has it as a part: a WordPress plugin with its own composer.json uses WordPress)
    let whole = |n: usize| if group == "php" { (0..n).find(|i| Path::new(&dir(*i)).join("index.php").is_file()).unwrap_or(n) } else { n };
    for m in marks(group) { if m.is_empty() { continue } for n in (0..=parts.len()).rev() { let d = dir(n); if m.iter().any(|f| Path::new(&d).join(f).is_file()) { return dir(whole(n)) } } }
    root.into()
}

type Key = (String, String, String);
/// What was decided, per project, language and folder: asked for at every key and hover, looked up on disk once, and again in the
/// background after a while (a manifest made since).
static KNOWN: Mutex<Option<HashMap<Key, (Instant, Option<String>)>>> = Mutex::new(None);
const AGAIN: Duration = Duration::from_secs(20);
fn key(root: &str, group: &str, path: &str) -> Key { (root.into(), group.into(), path.rsplit_once('/').map_or("", |x| x.0).into()) }
fn put(k: Key, v: Option<String>) { let mut g = KNOWN.lock().unwrap(); let m = g.get_or_insert_with(HashMap::new); if m.len() > 4000 { m.clear(); } m.insert(k, (Instant::now(), v)); }
/// Decided where the project is. Waits for another machine; an older Tern there: the project's folder.
pub fn ask(group: &str, root: &str, path: &str) -> String {
    let f = match super::remote::split(root) {
        None => folder_here(group, root, path),
        Some((id, _)) => super::remote::call_as::<String>(root, "lsp_folder", serde_json::json!({"group": group, "root": root, "path": path})).map(|f| if f.starts_with('/') { super::remote::join(id, &f) } else { f }).unwrap_or_else(|_| root.to_string()),
    };
    put(key(root, group, path), Some(f.clone())); f
}
/// The folder, without waiting. None: a project on another machine, not asked there yet (`ask` in the background).
pub fn folder(group: &str, root: &str, path: &str) -> Option<String> {
    let k = key(root, group, path); let far = super::remote::is_remote(root);
    let old = KNOWN.lock().unwrap().get_or_insert_with(HashMap::new).get_mut(&k).map(|x| { let due = x.0.elapsed() > AGAIN && x.1.is_some(); if due { x.0 = Instant::now(); } (due, x.1.clone()) });
    match old {
        Some((due, Some(f))) => { if due { let (g, r, p) = (group.to_string(), root.to_string(), path.to_string()); std::thread::spawn(move || ask(&g, &r, &p)); } Some(f) }
        _ if far => None,
        _ => Some(ask(group, root, path)),
    }
}
/// What is known of it: for the status bar and lists (never looks).
pub fn known(group: &str, root: &str, path: &str) -> String { KNOWN.lock().unwrap().as_ref().and_then(|m| m.get(&key(root, group, path)).and_then(|x| x.1.clone())).unwrap_or_else(|| root.to_string()) }

// ---------------------------------------------------------------------------------------------------- an engine's name
/// An engine's key: its project, its folder there and its language: `<project>::<group>`, `<project>::api::<group>`.
pub fn name(root: &str, folder: &str, group: &str) -> String { match folder.strip_prefix(root.trim_end_matches('/')).map(|r| r.trim_start_matches('/')).filter(|r| !r.is_empty()) { Some(rel) => format!("{root}::{rel}::{group}"), None => format!("{root}::{group}") } }
/// (project, folder in it ("": its top), group)
pub fn parts(key: &str) -> Option<(&str, &str, &str)> { let (r, g) = key.rsplit_once("::")?; let (root, rel) = r.split_once("::").unwrap_or((r, "")); Some((root, rel, g)) }

// ---------------------------------------------------------------------------------------------------- languages
/// The languages a project has, each with the folder its engine works in: found by their manifests near its top (and, for
/// JavaScript, by files of it: a package.json alone may only hold a build tool). Bounded: a huge folder costs the same.
pub fn langs_here(root: &str) -> Vec<(String, String)> {
    const DEEP: usize = 4; const MOST: usize = 20_000;
    let root = root.trim_end_matches('/'); let mut found: BTreeMap<&'static str, (usize, String)> = BTreeMap::new(); let mut js = 0;
    let w = ignore::WalkBuilder::new(root).max_depth(Some(DEEP)).follow_links(false).filter_entry(|e| !LIBS.contains(&e.file_name().to_string_lossy().as_ref())).sort_by_file_name(|a, b| a.cmp(b)).build();
    for e in w.flatten().take(MOST) {
        if !e.file_type().is_some_and(|t| t.is_file()) { continue }
        let name = e.file_name().to_string_lossy(); let p = e.path().to_string_lossy().into_owned();
        if matches!(name.rsplit_once('.').map(|x| x.1), Some("ts" | "tsx" | "js" | "jsx" | "mjs")) && !name.contains(".config.") { js += 1; }
        let g = match &*name { "composer.json" | "artisan" => "php", "pyproject.toml" | "setup.py" | "manage.py" | "requirements.txt" => "py", "go.mod" => "go", "Cargo.toml" => "rs", "tsconfig.json" | "jsconfig.json" | "package.json" => "ts", "pom.xml" | "build.gradle" => "java", "build.gradle.kts" => "kt", _ => continue };
        if found.get(g).is_none_or(|x| e.depth() < x.0) { found.insert(g, (e.depth(), folder_here(g, root, &p))); }
    }
    found.into_iter().filter(|(g, _)| *g != "ts" || js >= 5).map(|(g, (_, f))| (g.to_string(), f)).collect()
}
/// Where the project is; nothing from an older Tern there (its engines start with the first file, as before). Waits.
pub fn langs(root: &str) -> Vec<(String, String)> {
    let Some((id, _)) = super::remote::split(root) else { return langs_here(root) };
    super::remote::call_as::<Vec<(String, String)>>(root, "lsp_langs", serde_json::json!({"root": root})).unwrap_or_default().into_iter().map(|(g, f)| (g, super::remote::join(id, &f))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tree(n: &str, files: &[&str]) -> String {
        let d = std::env::temp_dir().join(format!("tern-lspfolder-{n}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        for f in files { let p = d.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap(); } d.to_string_lossy().to_string()
    }
    #[test]
    fn the_nearest_manifest_decides_the_folder() {
        let r = tree("near", &["package.json", "package-lock.json", "api/composer.json", "api/composer.lock", "api/packages/mail/composer.json", "api/packages/mail/src/a.php", "api/vendor/x/y/composer.json", "api/vendor/x/y/z.php", "api/app/User.php",
            "tools/go.mod", "tools/cmd/main.go", "ml/pyproject.toml", "ml/pkg/a.py", "ml/docs/requirements.txt", "ml/docs/conf.py", "lib.php"]);
        let f = |g: &str, p: &str| folder_here(g, &r, &format!("{r}/{p}")).strip_prefix(&r).unwrap().trim_start_matches('/').to_string();
        assert_eq!((f("php", "api/app/User.php").as_str(), f("php", "lib.php").as_str()), ("api", ""), "a file above every composer.json: the project's own");
        assert_eq!(f("php", "api/packages/mail/src/a.php"), "api", "a package of a workspace has no lock file: with the whole");
        assert_eq!(f("php", "api/vendor/x/y/z.php"), "api", "a library's file belongs to the project that uses it");
        assert_eq!((f("go", "tools/cmd/main.go").as_str(), f("py", "ml/pkg/a.py").as_str(), f("py", "ml/docs/conf.py").as_str(), f("ts", "web/a.ts").as_str(), f("css", "api/a.css").as_str()), ("tools", "ml", "ml", "", ""));
        assert_eq!(folder_here("php", &r, "/elsewhere/a.php"), r);
        let mut l = langs_here(&r); l.sort(); assert_eq!(l, [("go".to_string(), format!("{r}/tools")), ("php".into(), format!("{r}/api")), ("py".into(), format!("{r}/ml"))], "a package.json without JavaScript is no JavaScript project");
        let _ = std::fs::remove_dir_all(&r);
    }
    /// A WordPress and its plugins are one program: the plugin's own composer.json (and lock file) starts no engine that knows no WordPress.
    #[test]
    fn a_plugin_belongs_to_the_program_it_is_in() {
        let r = tree("plugin", &["index.php", "wp-load.php", "wp-content/plugins/shop/composer.json", "wp-content/plugins/shop/composer.lock", "wp-content/plugins/shop/index.php", "wp-content/plugins/shop/src/Cart.php", "wp-includes/lib/composer.json", "wp-content/themes/x/package.json"]);
        for p in ["index.php", "wp-content/plugins/shop/src/Cart.php", "wp-includes/lib/a.php"] { assert_eq!(folder_here("php", &r, &format!("{r}/{p}")), r, "{p}"); }
        assert_eq!(folder_here("ts", &r, &format!("{r}/wp-content/themes/x/a.js")), format!("{r}/wp-content/themes/x")); assert_eq!(langs_here(&r), [("php".to_string(), r.clone())]);
        // an app's own start page is in it
        let a = tree("app", &["api/composer.lock", "api/public/index.php", "api/app/User.php"]); for p in ["public/index.php", "app/User.php"] { assert_eq!(folder_here("php", &a, &format!("{a}/api/{p}")), format!("{a}/api")); }
        for d in [r, a] { let _ = std::fs::remove_dir_all(d); }
    }
    #[test]
    fn an_engines_key_names_its_folder() {
        assert_eq!((name("/p", "/p", "php"), name("/p", "/p/a/b", "php")), ("/p::php".to_string(), "/p::a/b::php".to_string()));
        assert_eq!((parts("/p::php"), parts("tern://X/p::a/b::php")), (Some(("/p", "", "php")), Some(("tern://X/p", "a/b", "php"))));
    }
}
