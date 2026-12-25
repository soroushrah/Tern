//! Files and git, ported from src-tauri/src/lib.rs (list_dir_impl, read_file_impl, write_file, parse_porcelain, git).
use std::{fs, path::Path, process::Command};

/// Up to here a file opens with everything on (over it: core/bigfile.rs).
pub const MAX_FILE_BYTES: u64 = 5 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub struct Entry { pub name: String, pub path: String, pub is_dir: bool }

fn is_hidden_entry(name: &str) -> bool { name == ".git" || name == ".DS_Store" }

pub fn list_dir(path: &Path) -> Result<Vec<Entry>, String> {
    let mut out = Vec::new();
    for e in fs::read_dir(path).map_err(|e| e.to_string())? {
        let e = e.map_err(|e| e.to_string())?;
        let name = e.file_name().to_string_lossy().to_string();
        if is_hidden_entry(&name) { continue }
        let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
        out.push(Entry { name, path: e.path().to_string_lossy().to_string(), is_dir });
    }
    out.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(out)
}

pub fn read_file(path: &Path) -> Result<String, String> {
    if super::remote::is_remote(&path.to_string_lossy()) { return Err("on the other machine".into()) }
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if meta.len() > MAX_FILE_BYTES { return Err("File is larger than 5 MB".into()) }
    String::from_utf8(fs::read(path).map_err(|e| e.to_string())?).map_err(|_| "Binary or non-UTF-8 file".into())
}

pub fn write_file(path: &str, content: &str) -> Result<(), String> {
    // a file on another Mac: sent there (a failure is reported when the answer comes)
    if super::remote::is_remote(path) { super::remote::write_async(path, content); return Ok(()) }
    if let Some(d) = Path::new(path).parent() { let _ = fs::create_dir_all(d); }
    write_or_back(path, || fs::write(path, content))
}
/// The same for a text kept in pieces (never one long copy of a large file).
pub fn write_pieces<'a, I: Iterator<Item = &'a str>>(path: &str, pieces: &dyn Fn() -> I) -> Result<(), String> {
    use std::io::Write; if let Some(d) = Path::new(path).parent() { let _ = fs::create_dir_all(d); }
    write_or_back(path, || { let mut f = std::io::BufWriter::with_capacity(1 << 20, fs::File::create(path)?); for p in pieces() { f.write_all(p.as_bytes())?; } f.flush() })
}
/// Writing empties a file first: when it then fails (a full disk), what was there is put back.
fn write_or_back(path: &str, write: impl Fn() -> std::io::Result<()>) -> Result<(), String> {
    let old = fs::read(path).ok();
    write().map_err(|e| { if let Some(old) = old.filter(|o| fs::read(path).ok().as_ref() != Some(o)) { let _ = fs::write(path, old); } e.to_string() })
}

/// (0.18.1) What Tern itself writes into a project goes through here (what a person saves in the editor: `write_file`):
/// `rel` is in the project's `.tern/`, never in another product's folder or beside the person's files.
pub fn write_own(root: &str, rel: &str, content: &str) -> Result<(), String> {
    if !rel.starts_with(".tern/") || rel.split('/').any(|p| p == ".." || p.is_empty()) { return Err(format!("Tern writes only into .tern/ of a project, not {rel}")) }
    write_file(&format!("{}/{rel}", root.trim_end_matches('/')), content)
}
/// (0.18.1) A folder in the project's `.tern/` for what is never shared (`.tern/` itself is, in git): made with a
/// `.gitignore` of its own, so git leaves it out in a worktree, in a folder inside a repository, and on another
/// machine alike. Gives its path. Waits when the project is on another machine.
pub fn own_private(root: &str, name: &str) -> Result<String, String> {
    const ALL: &str = "# Tern: only for this computer\n*\n";
    let (rel, dir) = (format!(".tern/{name}/.gitignore"), format!("{}/.tern/{name}", root.trim_end_matches('/')));
    if !super::remote::is_remote(root) {
        if fs::read_to_string(format!("{dir}/.gitignore")).is_ok_and(|t| t.lines().any(|l| l.trim() == "*")) { return Ok(dir) }
        return write_own(root, &rel, ALL).map(|_| dir)
    }
    // (with calls an older Tern there has too)
    let tmp = std::env::temp_dir().join(format!("tern-ignore-{}", super::store::uid())); fs::write(&tmp, ALL).map_err(|e| e.to_string())?;
    let _ = super::xfer::op(&dir, serde_json::json!({"op": "new_dir", "path": dir}));
    let r = super::xfer::put(&[(tmp.to_string_lossy().to_string(), Some(".gitignore".into()))], &dir, false, &|_, _| {});
    let _ = fs::remove_file(&tmp); r.map(|_| dir)
}

/// Parses `git status --porcelain=v1 -z` output into (absolute path, code M/A/D/R/?).
pub fn parse_porcelain(root: &Path, raw: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut parts = raw.split('\0').filter(|s| !s.is_empty());
    while let Some(p) = parts.next() {
        if p.len() < 4 { continue }
        let (xy, path) = (&p[..2], &p[3..]);
        let x = xy.chars().next().unwrap_or(' '); let y = xy.chars().nth(1).unwrap_or(' ');
        if x == 'R' || x == 'C' { parts.next(); }
        let code = if xy == "??" { "?" } else if x == 'A' || y == 'A' { "A" } else if x == 'D' || y == 'D' { "D" } else if x == 'R' { "R" } else { "M" };
        out.push((root.join(path).to_string_lossy().to_string(), code.into()));
    }
    out
}

pub fn git(root: &str, args: &[&str]) -> Result<String, String> {
    let o = Command::new("git").arg("-C").arg(root).args(args).env("LC_ALL", "C").output().map_err(|e| e.to_string())?;
    if o.status.success() { Ok(String::from_utf8_lossy(&o.stdout).to_string()) } else { Err(String::from_utf8_lossy(&o.stderr).to_string()) }
}
pub fn git_status(root: &str) -> Vec<(String, String)> {
    if super::remote::is_remote(root) { return vec![] }
    // (0.15.0) a folder of new files is one entry, at most Settings' "Git status limit" (core/gitstat.rs)
    super::gitstat::status_list(root, super::gitstat::limit())
}
pub fn git_branch(root: &str) -> Option<String> { if super::remote::is_remote(root) { return None } git(root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) }
pub fn git_show_head(root: &str, path: &str) -> String {
    let top = git(root, &["rev-parse", "--show-toplevel"]).unwrap_or_default();
    let rel = Path::new(path).strip_prefix(top.trim()).map(|p| p.to_string_lossy().to_string()).unwrap_or(path.to_string());
    git(root, &["show", &format!("HEAD:{rel}")]).unwrap_or_default()
}

/// A file's language: (the editor's grammar for its highlighting, the name the status bar shows). Grammars are the ones
/// gpui-component bundles (Cargo.toml); a language without its own grammar takes the nearest one (SCSS and Less: CSS,
/// Vue and Blade: HTML, a Dockerfile: the shell's), and anything else is plain text.
pub fn language_of(path: &str) -> (&'static str, &'static str) {
    let n = path.rsplit('/').next().unwrap_or("").to_lowercase();
    if n.ends_with(".blade.php") { return ("html", "Blade") }
    if n == ".env" || n.starts_with(".env.") || n.ends_with(".env") { return ("bash", "Env") }
    match n.as_str() {
        "dockerfile" | "containerfile" => return ("bash", "Dockerfile"),
        "makefile" | "gnumakefile" | "bsdmakefile" => return ("make", "Makefile"),
        "cmakelists.txt" => return ("cmake", "CMake"),
        "gemfile" | "rakefile" | "podfile" | "fastfile" | "appfile" | "brewfile" | "vagrantfile" | "guardfile" | "dangerfile" | "gemfile.lock" => return ("ruby", "Ruby"),
        "cargo.lock" | "poetry.lock" | "uv.lock" | "pdm.lock" => return ("toml", "TOML"),
        "composer.lock" | "package-lock.json" | ".babelrc" | ".prettierrc" | ".eslintrc" | "tsconfig.json" | "jsconfig.json" => return ("json", "JSON"),
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" | ".zprofile" | ".zshenv" => return ("bash", "Shell"),
        "go.mod" | "go.work" | "go.sum" => return ("text", "Go module"),
        _ => {}
    }
    if n.starts_with("dockerfile.") || n.ends_with(".dockerfile") { return ("bash", "Dockerfile") }
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "php" | "phtml" | "php3" | "php4" | "php5" | "inc" => ("php", "PHP"),
        "html" | "htm" | "xhtml" | "shtml" => ("html", "HTML"), "xml" | "xsd" | "xsl" | "svg" | "plist" | "xaml" | "csproj" => ("html", "XML"), "vue" => ("html", "Vue"),
        "svelte" => ("svelte", "Svelte"), "astro" => ("html", "Astro"), "erb" => ("erb", "ERB"), "ejs" => ("html", "EJS"),
        "js" | "jsx" | "mjs" | "cjs" => ("javascript", "JavaScript"), "ts" | "mts" | "cts" => ("typescript", "TypeScript"), "tsx" => ("tsx", "TypeScript"),
        "py" | "pyi" | "pyw" => ("python", "Python"), "rs" => ("rust", "Rust"), "go" => ("go", "Go"),
        "c" => ("c", "C"), "h" | "cpp" | "cc" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "ino" | "mm" => ("cpp", match ext { "mm" => "Objective-C++", "h" => "C / C++ header", _ => "C++" }),
        "cs" | "csx" => ("csharp", "C#"), "rb" | "rake" | "gemspec" | "ru" | "podspec" => ("ruby", "Ruby"), "swift" => ("swift", "Swift"),
        "java" => ("java", "Java"), "kt" | "kts" => ("kotlin", "Kotlin"), "lua" => ("lua", "Lua"), "zig" | "zon" => ("zig", "Zig"), "ex" | "exs" => ("elixir", "Elixir"),
        "proto" => ("proto", "Protocol Buffers"), "graphql" | "gql" | "graphqls" => ("graphql", "GraphQL"), "diff" | "patch" => ("diff", "Diff"), "cmake" => ("cmake", "CMake"), "mk" | "mak" => ("make", "Makefile"),
        "json" | "jsonc" | "json5" | "webmanifest" | "har" | "geojson" | "ipynb" => ("json", "JSON"), "md" | "mdx" | "markdown" => ("markdown", "Markdown"),
        "yml" | "yaml" => ("yaml", "YAML"), "sql" | "pgsql" | "mysql" => ("sql", "SQL"), "toml" => ("toml", "TOML"),
        "css" | "pcss" | "postcss" => ("css", "CSS"), "scss" => ("css", "SCSS"), "less" => ("css", "Less"),
        "sh" | "bash" | "zsh" | "ksh" => ("bash", "Shell"), "properties" | "props" => ("bash", "Properties"),
        "lock" => ("text", "Lock"),
        _ => ("text", "Text"),
    }
}

/// File kinds and their badges (src/lib/editor.ts kindOf + BADGES).
/// The start of a small text file (None: not there, or no text).
pub fn read_head(p: &std::path::Path, most: u64) -> Option<String> { use std::io::Read; let mut s = vec![]; std::fs::File::open(p).ok()?.take(most).read_to_end(&mut s).ok()?; Some(String::from_utf8_lossy(&s).into_owned()) }
pub fn kind_of(path: &str) -> &'static str {
    let n = path.rsplit('/').next().unwrap_or("").to_lowercase();
    if n.ends_with(".blade.php") { return "blade" }
    if n == ".env" || n.starts_with(".env.") { return "env" }
    if n.ends_with(".lock") || n == "package-lock.json" { return "lock" }
    let ext = n.rsplit_once('.').map(|(_, e)| e).unwrap_or("");
    match ext {
        "php" => "php", "ts" | "mts" | "cts" => "ts", "tsx" => "tsx", "js" | "jsx" | "mjs" | "cjs" => "js", "py" => "py", "rs" => "rs", "json" => "json", "md" => "md",
        "yml" | "yaml" => "yml", "sql" => "sql", "toml" => "toml", "css" => "css", "html" | "htm" => "html", "sh" | "zsh" | "bash" => "sh", "xml" => "xml",
        "java" => "java", "kt" | "kts" => "kt", "properties" => "props", "vue" => "vue", _ => "file",
    }
}
pub fn badge(kind: &str) -> (&'static str, u32) {
    match kind {
        "php" => ("PHP", 0x8d97e0), "blade" => ("BLD", 0xf08aa0), "ts" => ("TS", 0x6fa8ff), "tsx" => ("TSX", 0x5fd3d0), "js" => ("JS", 0xf2c76d),
        "py" => ("PY", 0xf2c76d), "rs" => ("RS", 0xe08a63), "json" => ("{ }", 0xf2b66d), "md" => ("MD", 0x98a0b0), "env" => ("ENV", 0x8fd19e),
        "yml" => ("YML", 0xb794f6), "sql" => ("SQL", 0x5fd3d0), "toml" => ("TML", 0xe08a63), "css" => ("CSS", 0xb794f6), "html" => ("HTM", 0xf08aa0),
        "sh" => ("SH", 0x8fd19e), "lock" => ("LCK", 0x7f8796), "xml" => ("XML", 0xf2b66d), "java" => ("JVA", 0xe08a63), "kt" => ("KT", 0xb794f6),
        "props" => ("PRP", 0x8fd19e), "vue" => ("VUE", 0x5fcf9a), _ => ("TXT", 0x7f8796),
    }
}

/// (tests only) A place of this test program's own, empty when it is first asked for: the system gives a process number again, and an
/// earlier program with it left its files there.
pub fn test_dir(name: &str) -> std::path::PathBuf {
    static SEEN: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let p = std::env::temp_dir().join(format!("tern-{name}-{}", std::process::id())); let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.iter().any(|x| x == name) { seen.push(name.to_string()); let _ = std::fs::remove_dir_all(&p); let _ = std::fs::remove_file(&p); }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    /// What an earlier test program with this process number left is not taken for this one's (a breakpoint was there already).
    #[test]
    fn a_tests_own_place_begins_empty() {
        let p = std::env::temp_dir().join(format!("tern-test-place-{}", std::process::id())); std::fs::create_dir_all(&p).unwrap(); let f = p.join("left.json"); std::fs::write(&f, "{}").unwrap();
        assert_eq!(test_dir("test-place"), p); assert!(!f.exists()); std::fs::create_dir_all(&p).unwrap(); std::fs::write(&f, "{}").unwrap(); assert!(test_dir("test-place").join("left.json").exists()); let _ = std::fs::remove_dir_all(&p);
    }
    /// (0.18.1) A save that fails on a full disk had emptied the file.
    #[test]
    fn a_save_that_fails_leaves_the_file_as_it_was() {
        let f = std::env::temp_dir().join(format!("tern-write-back-{}", std::process::id())); let p = f.to_string_lossy().to_string(); std::fs::write(&f, "old text").unwrap();
        let full = || { std::fs::write(&f, "ne")?; Err(std::io::Error::other("No space left on device")) };
        assert_eq!(write_or_back(&p, full).unwrap_err(), "No space left on device"); assert_eq!(std::fs::read_to_string(&f).unwrap(), "old text");
        write_file(&p, "new").unwrap(); assert_eq!(std::fs::read_to_string(&f).unwrap(), "new"); let _ = std::fs::remove_file(f);
    }
    /// Audit 2026-12 section 1: Go, C / C++, C#, Ruby, Swift, Svelte, SCSS, Dockerfile and Makefile files were plain
    /// text (the grammars were there, the names not mapped).
    #[test]
    fn common_languages_get_their_grammar() {
        for (f, g) in [("main.go", "go"), ("a.c", "c"), ("a.h", "cpp"), ("a.hpp", "cpp"), ("a.cc", "cpp"), ("Program.cs", "csharp"), ("app.rb", "ruby"), ("Gemfile", "ruby"),
            ("View.swift", "swift"), ("App.svelte", "svelte"), ("a.scss", "css"), ("a.less", "css"), ("Dockerfile", "bash"), ("Makefile", "make"), ("a.mjs", "javascript"),
            ("a.cjs", "javascript"), ("a.jsx", "javascript"), ("a.mts", "typescript"), ("build.gradle.kts", "kotlin"), (".env.local", "bash"), ("init.lua", "lua"), ("a.zig", "zig"),
            ("mix.exs", "elixir"), ("schema.graphql", "graphql"), ("a.proto", "proto"), ("CMakeLists.txt", "cmake"), ("x.diff", "diff"), ("a.jsonc", "json"), ("a.htm", "html"),
            ("v.blade.php", "html"), ("a.php", "php"), ("Cargo.lock", "toml"), ("notes.txt", "text")] {
            assert_eq!(language_of(&format!("/p/{f}")).0, g, "{f}");
        }
        assert_eq!(language_of("/p/a.scss").1, "SCSS");
        assert_eq!(kind_of("/p/a.cjs"), "js");
    }
    #[test]
    fn porcelain_codes() {
        let v = parse_porcelain(Path::new("/r"), " M a.php\0?? b.txt\0A  c.rs\0R  new.rs\0old.rs\0");
        assert_eq!(v, vec![("/r/a.php".into(), "M".into()), ("/r/b.txt".into(), "?".into()), ("/r/c.rs".into(), "A".into()), ("/r/new.rs".into(), "R".into())]);
    }
}

/// The shell Tern runs its own commands with (`<shell> -lc <command>`: Doctor, `!command`, the status line, finding
/// claude): zsh on a Mac, as always; on Linux the user's when it speaks sh (bash, zsh, sh, dash, ksh), else bash, else
/// sh (fish, tcsh or nushell do not run these commands; a service account's nologin runs nothing).
pub fn login_shell() -> String {
    if cfg!(target_os = "macos") { return "/bin/zsh".into() }
    let sh_like = |p: &str| matches!(std::path::Path::new(p).file_name().and_then(|n| n.to_str()), Some("bash" | "zsh" | "sh" | "dash" | "ksh" | "mksh"));
    std::env::var("SHELL").ok().filter(|s| sh_like(s) && std::path::Path::new(s).exists())
        .unwrap_or_else(|| if std::path::Path::new("/bin/bash").exists() { "/bin/bash".into() } else { "/bin/sh".into() })
}
/// The user's own shell for a terminal (any shell they chose, fish included); a service account's nologin or false
/// gets login_shell's.
pub fn user_shell() -> String {
    std::env::var("SHELL").ok().filter(|s| !s.is_empty() && std::path::Path::new(s).exists() && !s.ends_with("nologin") && !s.ends_with("/false"))
        .unwrap_or_else(login_shell)
}

/// The shell Tern runs commands with on Linux (`<shell> -lc <command>`): the user's when it can be used, else bash,
/// else sh — a new server often has no zsh, and a service has no $SHELL.
#[cfg(all(test, not(target_os = "macos")))]
mod linux_shell_tests {
    use super::login_shell;
    /// One at a time: they change $SHELL.
    static SHELL: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn with_shell<T>(v: Option<&str>, f: impl FnOnce() -> T) -> T {
        let _g = SHELL.lock().unwrap_or_else(|e| e.into_inner());
        let old = std::env::var("SHELL").ok();
        unsafe { match v { Some(v) => std::env::set_var("SHELL", v), None => std::env::remove_var("SHELL") } }
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        unsafe { match old { Some(v) => std::env::set_var("SHELL", v), None => std::env::remove_var("SHELL") } }
        match r { Ok(v) => v, Err(e) => std::panic::resume_unwind(e) }
    }
    fn says_hi(shell: &str) -> bool { std::process::Command::new(shell).args(["-lc", "echo hi"]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "hi") }

    #[test]
    fn without_a_shell_of_the_users_it_is_bash_or_sh() {
        for v in [None, Some("/no/such/shell")] {
            let s = with_shell(v, login_shell);
            assert!(s == "/bin/bash" || s == "/bin/sh", "$SHELL = {v:?}: {s}");
            assert!(std::path::Path::new(&s).exists() && says_hi(&s), "{s} runs a command");
        }
        // the user's own shell when there is one
        assert_eq!(with_shell(Some("/bin/sh"), login_shell), "/bin/sh");
    }

    /// Review 0.6.1, finding L2: an account made for a service has /usr/sbin/nologin (or /bin/false) as its shell;
    /// it exists, so it is taken, and every command "runs" it instead.
    #[test]
    fn an_account_without_a_login_shell_still_runs_commands() {
        let no = ["/usr/sbin/nologin", "/sbin/nologin", "/bin/false", "/usr/bin/false"].into_iter().find(|p| std::path::Path::new(p).exists()).expect("nologin or false");
        let s = with_shell(Some(no), login_shell);
        assert!(says_hi(&s), "$SHELL = {no}: `{s} -lc 'echo hi'` does not run the command");
    }
}

/// Review 0.6.1, finding M1: Tern's own commands (Doctor, the formatter's set-up, the status line, finding claude) are
/// written for sh / zsh / bash. Up to 0.6.0 a Mac ran them with /bin/zsh; now they go to $SHELL, whatever it is.
#[cfg(test)]
mod own_commands_tests {
    #[test]
    fn terns_own_commands_run_whatever_the_users_shell_is() {
        // tcsh is on every Mac; fish where it is installed
        let Some(sh) = ["/bin/tcsh", "/usr/bin/tcsh", "/opt/homebrew/bin/fish", "/usr/local/bin/fish", "/usr/bin/fish"].into_iter().find(|p| std::path::Path::new(p).exists()) else { eprintln!("no tcsh or fish here to try with: skipped"); return };
        let old = std::env::var("SHELL").ok();
        unsafe { std::env::set_var("SHELL", sh); }
        // the formatter's set-up for Python (src-tauri/src/extras.rs formatter_install_script), without the install
        let out = crate::core::files::shell_exec("/", "if command -v sh >/dev/null 2>&1; then echo found; else echo missing; fi");
        unsafe { match old { Some(v) => std::env::set_var("SHELL", v), None => std::env::remove_var("SHELL") } }
        assert_eq!(out.as_deref().map(str::trim), Ok("found"), "with $SHELL = {sh}");
    }
}

/// (0.18.1) What Tern writes into a project, and what git sees of it.
#[cfg(test)]
mod own_files_tests {
    use super::*;
    fn git(d: &Path, a: &[&str]) -> String { let o = std::process::Command::new("git").arg("-C").arg(d).args(["-c", "user.name=t", "-c", "user.email=t@example.com"]).args(a).output().unwrap(); assert!(o.status.success(), "git {a:?}: {}", String::from_utf8_lossy(&o.stderr)); String::from_utf8_lossy(&o.stdout).into() }
    fn repo(d: &Path) { let _ = fs::remove_dir_all(d); fs::create_dir_all(d.join("web")).unwrap(); fs::write(d.join("web/a.txt"), "a").unwrap(); git(d, &["init", "-q"]); git(d, &["add", "-A"]); git(d, &["commit", "-qm", "one"]); }
    /// A picture in the folder for them, as git sees the project.
    fn seen(root: &str) -> String { let at = format!("{root}/.tern/screenshots"); fs::write(format!("{at}/a page.png"), "png").unwrap(); git(Path::new(root), &["status", "--porcelain", "-uall"]) }
    #[test]
    fn only_the_projects_own_tern_folder_is_written() {
        let d = std::env::temp_dir().join(format!("tern-own-{}", std::process::id())); let _ = fs::remove_dir_all(&d); fs::create_dir_all(&d).unwrap(); let r = d.to_string_lossy().to_string();
        for bad in [".vscode/tasks.json", ".idea/x.xml", "tasks.json", "../.tern/tasks.json", ".tern/../.vscode/tasks.json", ".tern//etc/x", ".tern", ".tern/", "/tmp/x", ".ternx/a", ""] { assert!(write_own(&r, bad, "x").is_err(), "{bad}"); }
        assert_eq!(fs::read_dir(&d).unwrap().count(), 0, "nothing was made");
        write_own(&format!("{r}/"), ".tern/queries/a.sql", "x").unwrap(); assert_eq!(fs::read_to_string(d.join(".tern/queries/a.sql")).unwrap(), "x"); let _ = fs::remove_dir_all(&d);
    }
    /// Page pictures stay out of git wherever the project is: a repository, a worktree opened as a project (its `.git`
    /// is a file), a folder inside a repository.
    #[test]
    fn a_private_folder_is_never_seen_by_git() {
        let d = std::env::temp_dir().join(format!("tern-priv-{}", std::process::id())); repo(&d); let r = d.to_string_lossy().to_string();
        git(&d, &["worktree", "add", "-q", ".wt/two"]);
        for root in [r.clone(), format!("{r}/.wt/two"), format!("{r}/web")] {
            assert_eq!(own_private(&root, "screenshots").unwrap(), format!("{root}/.tern/screenshots")); assert!(!seen(&root).contains("screenshots"), "{root}: {}", seen(&root));
            // what the person shares from `.tern/` still shows
            write_own(&root, ".tern/tasks.json", "{}").unwrap(); let s = seen(&root); assert!(s.contains(".tern/tasks.json") && !s.contains("screenshots"), "{s}");
        }
        // the person's own rules in it stay, as long as they leave everything out
        let own = format!("{r}/.tern/screenshots/.gitignore"); fs::write(&own, "*\n# mine\n").unwrap(); own_private(&r, "screenshots").unwrap(); assert_eq!(fs::read_to_string(&own).unwrap(), "*\n# mine\n");
        let _ = fs::remove_dir_all(&d);
    }
    /// And in a project on another machine.
    #[test]
    fn a_private_folder_on_another_machine_is_never_seen_by_git() {
        let _g = crate::core::remote::testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let home = crate::core::remote::testkit::home("priv", "/usr/bin/false"); let d = home.dir.join("shop"); repo(&d); let there = d.to_string_lossy().to_string();
        let root = crate::core::remote::join(&home.id, &there); assert_eq!(own_private(&root, "screenshots").unwrap(), format!("{root}/.tern/screenshots"));
        assert_eq!(seen(&there), "", "git there"); own_private(&root, "screenshots").unwrap(); assert_eq!(seen(&there), "", "and again");
    }
}

/// (0.9.8) Start a program, trying again for a moment when Linux says "Text file busy" (ETXTBSY): a program file just
/// written is held open for writing by any process that another thread started at that same instant, until that
/// process runs its own program. Go's runtime does the same. Elsewhere the first answer is the answer.
pub fn spawn(c: &mut std::process::Command) -> std::io::Result<std::process::Child> {
    let mut tries = 0;
    loop {
        match c.spawn() {
            Err(e) if e.raw_os_error() == Some(26) && tries < 20 => { tries += 1; std::thread::sleep(std::time::Duration::from_millis(25)); }
            r => return r,
        }
    }
}
/// The same for `output()`.
pub fn output(c: &mut std::process::Command) -> std::io::Result<std::process::Output> {
    c.stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    spawn(c)?.wait_with_output()
}
