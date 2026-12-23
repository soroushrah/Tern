//! (0.18.0) The one rule for opening what someone points at (a path in the chat, a terminal, a file, a Markdown
//! preview), run where the project is. An absolute or `~/` path is that very file; a short one is looked for from the
//! place it was written (`near`: the session's, file's or terminal's folder), the project's own copy it was written in
//! (`own`: a session's worktree), the project, then the session's extra folders (`dirs`); not there: the files whose path
//! ends that way (the search index), of that own copy first. `:12`, `:12:5`, `#L12` and `(12,5)`
//! after it are the place in the file. Also: which words of a line are an address or a path (terminal, editor).
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::ops::Range;
use std::path::Path;
use std::sync::OnceLock;
use regex::Regex;

#[derive(Serialize, Deserialize, Default, Clone, Debug)]
pub struct Ask {
    pub target: String,
    #[serde(default)] pub root: String,
    /// looked in before the project's folder
    #[serde(default)] pub near: Vec<String>,
    /// the session's worktree it was written in: a copy of the project that comes before the project itself
    #[serde(default)] pub own: String,
    /// looked in after it
    #[serde(default)] pub dirs: Vec<String>,
    /// only where it says (the underline under the pointer): no search for a path that ends that way
    #[serde(default)] pub exact: bool,
    /// a terminal of the asking device: its shell's folder now is looked in first
    #[serde(default)] pub tid: String,
}
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
#[serde(rename_all = "lowercase")]
pub enum Kind { File, Dir, Many, #[default] None }
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Found {
    pub kind: Kind,
    /// the file or folder, or every file that fits (`Many`), as full paths
    #[serde(default)] pub paths: Vec<String>,
    #[serde(default)] pub line: Option<u32>,
    #[serde(default)] pub col: Option<u32>,
}
/// Files listed when several fit.
pub const MANY: usize = 50;

/// What a path in the text can mean, the likeliest first: as written, without the place after it, without a mention's
/// `@`, and with `%20` read as a space (a Markdown link).
fn readings(target: &str) -> Vec<(String, Option<u32>, Option<u32>)> {
    static PLACE: OnceLock<Regex> = OnceLock::new();
    let re = PLACE.get_or_init(|| Regex::new(r"^(.+?)(?::(\d+)(?:[:.](\d+))?(?:-\d+(?::\d+)?)?:?|#L(\d+)(?:C(\d+))?(?:-L?\d+(?:C\d+)?)?|\((\d+)(?:,\s*(\d+))?\):?|#[^/]*|:)$").unwrap());
    let t = target.trim();
    let t = t.strip_prefix("file://localhost").or_else(|| t.strip_prefix("file://")).unwrap_or(t);
    let mut out: Vec<(String, Option<u32>, Option<u32>)> = vec![];
    let mut add = |p: &str, l, c| if !p.is_empty() && !out.iter().any(|x| x.0 == p) { out.push((p.to_string(), l, c)); };
    let decoded = percent_decode(t);
    for t in [t, decoded.as_str()] {
        for t in [Some(t), t.strip_prefix('@')].into_iter().flatten() {
            add(t, None, None);
            if let Some(c) = re.captures(t) {
                let n = |i: usize| c.get(i).and_then(|m| m.as_str().parse::<u32>().ok());
                add(&c[1], n(2).or(n(4)).or(n(6)), n(3).or(n(5)).or(n(7)));
            }
        }
    }
    out
}
/// The path of a target as said to the person: without the place after it.
pub fn plain(target: &str) -> String { let r = readings(target); r.get(1).or(r.first()).map(|x| x.0.clone()).unwrap_or_default() }

pub fn percent_decode(s: &str) -> String {
    if !s.contains('%') { return s.to_string() }
    let b = s.as_bytes(); let mut out = Vec::with_capacity(b.len()); let mut i = 0;
    while i < b.len() {
        let hex = |x: u8| (x as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) { out.push((h * 16 + l) as u8); i += 3; } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}
/// A path made safe inside a link or an address (`/` stays).
pub fn percent_encode(s: &str) -> String { s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"/._-~@:+".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

/// `a/./b/../c` as `a/c`, by its words only.
fn tidy(p: &str) -> String {
    let mut v: Vec<&str> = vec![];
    for s in p.split('/') { match s { "" | "." => {} ".." => { v.pop(); } s => v.push(s) } }
    format!("/{}", v.join("/"))
}
fn look(p: &str) -> Option<Kind> { let m = std::fs::metadata(p).ok()?; Some(if m.is_dir() { Kind::Dir } else { Kind::File }) }

/// The answer, on the machine that has the files. Waits (the disk, the search index): not for the window's thread.
pub fn resolve_here(a: &Ask) -> Found {
    if a.target.len() > 4096 || a.target.contains(['\0', '\n']) { return Found::default() }
    let home = std::env::var("HOME").unwrap_or_default();
    let all = readings(&a.target);
    let roots: Vec<&str> = [&a.own, &a.root].into_iter().chain(&a.dirs).map(String::as_str).collect();
    let found = |k, p: String, l, c| Found { kind: k, paths: vec![in_roots(&p, &roots)], line: l, col: c };
    for (p, l, c) in &all {
        if p == "~" || p.starts_with("~/") { let f = tidy(&format!("{home}/{}", p[1..].trim_start_matches('/'))); if let Some(k) = look(&f) { return found(k, f, *l, *c) } continue }
        if p.starts_with('/') { let f = tidy(p); if let Some(k) = look(&f) { return found(k, f, *l, *c) } }
        // (a path from the project's top, `/docs/a.md`, as links in a repository's Markdown are: only when no such file)
        for base in a.near.iter().chain([&a.own, &a.root]).chain(a.dirs.iter()).filter(|b| b.starts_with('/')) {
            if p.starts_with('/') && *base != a.root && *base != a.own { continue }
            let f = tidy(&format!("{base}/{p}")); if let Some(k) = look(&f) { return found(k, f, *l, *c) }
        }
    }
    if a.exact || a.root.is_empty() { return Found::default() }
    for (p, l, c) in &all {
        if p.starts_with(['/', '~']) { continue }
        let mut end = p.trim_end_matches('/'); while let Some(r) = end.strip_prefix("./").or_else(|| end.strip_prefix("../")) { end = r; }
        if end.is_empty() || end == "." || end == ".." { continue }
        for root in [&a.own, &a.root].into_iter().filter(|r| r.starts_with('/')) {
        let (files, dir) = super::findex::ending(root, end, MANY);
        let full = |r: &String| format!("{}/{r}", root.trim_end_matches('/'));
        match files.len() { 0 => if let Some(d) = dir { return found(Kind::Dir, full(&d), None, None) }, 1 => return found(Kind::File, full(&files[0]), *l, *c), _ => return Found { kind: Kind::Many, paths: files.iter().map(full).collect(), line: *l, col: *c } }
        }
    }
    Found::default()
}
pub fn host_call(a: &serde_json::Value) -> Result<serde_json::Value, String> { let a: Ask = serde_json::from_value(a.clone()).map_err(|e| e.to_string())?; Ok(json!(resolve_here(&a))) }

/// The answer for a project here or on another machine (its own files, its own home). Paths of another machine come
/// back as tern:// paths. Waits: not for the window's thread.
pub fn resolve(a: &Ask) -> Result<Found, String> {
    let Some((id, root)) = super::remote::split(&a.root) else { return Ok(resolve_here(a)) };
    let host = |v: &Vec<String>| -> Vec<String> { v.iter().map(|d| super::remote::host_path(d)).collect() };
    let ask = Ask { root: root.to_string(), near: host(&a.near), dirs: host(&a.dirs), own: super::remote::host_path(&a.own), target: super::remote::host_path(&a.target), ..a.clone() };
    let mut f = match super::remote::call(&a.root, "open_target", json!(ask)) {
        Ok(v) => serde_json::from_value::<Found>(v).map_err(|e| e.to_string())?,
        // an older Tern there (it answers a viewer "(viewer)" for a call it has not heard of): the place it says, as
        // before 0.18.0; reading it says when it is not there, or not allowed
        Err(e) if e.contains("does not know") || e.contains("(viewer)") => {
            if a.exact { return Ok(Found::default()) }
            as_written(&ask, &super::remote::home_of(id).unwrap_or_default())
        }
        Err(e) => return Err(e),
    };
    for p in f.paths.iter_mut() { *p = super::remote::join(id, p); }
    Ok(f)
}

/// The place a path says, without looking: next to where it is written, else in the project.
fn as_written(a: &Ask, home: &str) -> Found {
    let all = readings(&a.target); let Some((p, line, col)) = all.get(1).or(all.first()).cloned() else { return Found::default() };
    let p = if let Some(r) = p.strip_prefix("~/") { format!("{home}/{r}") } else if p.starts_with('/') { p } else { tidy(&format!("{}/{p}", a.near.first().unwrap_or(&a.root))) };
    Found { kind: Kind::File, paths: vec![p], line, col }
}
/// A path here as one of these folders says it: a project opened through a link (`/tmp/x`) has its files under that name,
/// while programs, language servers and the system say the real one (`/private/tmp/x/a.rs`). Without this the same file
/// opens a second time, as one outside the project. In none of them (or not there): as it is. Reads the disk only for a
/// path that is not in one of them as written.
pub fn in_roots(path: &str, roots: &[&str]) -> String {
    let under = |p: &str, r: &str| p.strip_prefix(r.trim_end_matches('/')).filter(|x| x.is_empty() || x.starts_with('/')).map(str::to_string);
    let roots: Vec<&str> = roots.iter().copied().filter(|r| r.len() > 1 && r.starts_with('/')).collect();
    if !path.starts_with('/') || roots.iter().any(|r| under(path, r).is_some()) { return path.to_string() }
    let real = |p: &str| std::fs::canonicalize(p).ok().map(|p| p.to_string_lossy().to_string());
    let Some(p) = (!roots.is_empty()).then(|| real(path)).flatten() else { return path.to_string() };
    roots.iter().find_map(|r| under(&p, &real(r)?).map(|x| format!("{}{x}", r.trim_end_matches('/')))).unwrap_or_else(|| path.to_string())
}
/// The folder a program is in now, as the project's own path says it.
pub fn cwd_in(pid: u32, roots: &[&str]) -> Option<String> { cwd_of_pid(pid).map(|d| in_roots(&d, roots)) }
/// The folder a program is in now (a shell after `cd`).
pub fn cwd_of_pid(pid: u32) -> Option<String> {
    #[cfg(target_os = "linux")] { return std::fs::read_link(format!("/proc/{pid}/cwd")).ok().map(|p| p.to_string_lossy().to_string()) }
    #[cfg(target_os = "macos")] {
        let mut i: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
        let n = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
        if unsafe { libc::proc_pidinfo(pid as i32, libc::PROC_PIDVNODEPATHINFO, 0, &mut i as *mut _ as *mut libc::c_void, n) } != n { return None }
        let p = unsafe { std::ffi::CStr::from_ptr(i.pvi_cdir.vip_path.as_ptr() as *const libc::c_char) }.to_string_lossy().to_string();
        return Some(p).filter(|p| p.starts_with('/'))
    }
    #[allow(unreachable_code)] { let _ = pid; None }
}

// ------------------------------------------------------------------ what in a line is a link
/// Name endings that make a bare word (`main.rs`) a file's name.
pub const EXT: &str = "php|ts|tsx|js|jsx|mjs|cjs|mts|cts|py|pyi|ipynb|rs|json|jsonc|json5|jsonl|md|mdx|markdown|css|scss|sass|less|html|htm|vue|svelte|astro|yml|yaml|toml|sql|sh|bash|zsh|ps1|bat|lock|blade|txt|env|xml|go|java|rb|erb|c|h|cc|cpp|hpp|cs|csproj|sln|swift|kt|kts|gradle|plist|dart|lua|proto|graphql|prisma|tf|hcl|ini|conf|csv|tsv|svg|png|jpg|jpeg|gif|webp|ico|pdf|docx|xlsx|pptx|zip|sqlite|diff|patch";
const BARE: &str = r"Makefile|Dockerfile|LICENSE|Gemfile|Procfile|Rakefile|Justfile|justfile|Jenkinsfile|Vagrantfile|\.env(?:\.\w+)?|\.gitignore|\.gitattributes|\.dockerignore|\.editorconfig|\.npmrc|\.nvmrc|\.prettierrc|\.eslintrc";
const PLACE: &str = r"(?::\d+(?:[:.]\d+)?(?:-\d+)?|#L\d+(?:-L?\d+)?|\(\d+(?:,\s*\d+)?\))?";
/// Whether a whole word (or `code`) reads as a path: `src/a.rs:12`, `main.rs`, `~/x`, `../a/b`, `repo/my docs/a.md`.
pub fn looks_like_path(s: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| Regex::new(&format!(r#"^(?:(?:~|\.{{1,2}})(?:/[^\s"'`<>|*?]*)+|/?(?:[^\s/"'`<>|*?:(){{}}$=,;&]+/)+(?:[^\s/"'`<>|*?:(){{}}$=,;&]+\.[A-Za-z][A-Za-z0-9]{{0,11}}|{BARE})?|/(?:Users|home|tmp|private|var|etc|opt|usr|srv|mnt|root|Volumes|Library|Applications)(?:/[^\s"'`<>|*?:]+)+|[\w@.+-]*\w\.(?:{EXT})|{BARE}|(?:~|\.{{1,2}})?/?[^\s/"'`<>|*?:(){{}}$=,;&]+/[^"'`<>|*?:$={{}}]*[^\s"'`<>|*?:$={{}}]\.[A-Za-z][A-Za-z0-9]{{0,11}}){PLACE}$"#)).unwrap());
    s.len() <= 1024 && !s.contains("://") && !s.contains(" -") && re.is_match(s)
}
/// An address the browser or Tern opens (`https://…`), as opposed to a path.
pub fn is_web(s: &str) -> bool { let l = s.trim_start().get(..8).unwrap_or(s).to_ascii_lowercase(); l.starts_with("http://") || l.starts_with("https://") }
/// An address of the machine itself: `localhost`, `127.…`, `0.0.0.0`, `[::1]`, `x.localhost`.
pub fn is_loopback(url: &str) -> bool {
    let rest = url.trim().split_once("://").map(|x| x.1).unwrap_or(url); let auth = rest.split(['/', '?', '#']).next().unwrap_or(""); let host = auth.rsplit('@').next().unwrap_or("");
    let host = if let Some(r) = host.strip_prefix('[') { r.split(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    let h = host.to_ascii_lowercase();
    h == "localhost" || h.ends_with(".localhost") || h == "0.0.0.0" || h == "::1" || h == "::" || h.parse::<std::net::Ipv4Addr>().is_ok_and(|a| a.is_loopback())
}
/// Every web address of a line, without the punctuation of the sentence around it.
pub fn addresses(line: &str) -> Vec<Range<usize>> {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r#"(?i)\bhttps?://[^\s<>"'`\x00-\x1f|\\^{}]+"#).unwrap()).find_iter(line).filter_map(|m| {
        let mut s = m.as_str();
        loop {
            let Some(c) = s.chars().last() else { break };
            let open = match c { ')' => '(', ']' => '[', _ => ' ' };
            if matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '*' | '…' | '。' | '，') || (open != ' ' && s.matches(c).count() > s.matches(open).count()) { s = &s[..s.len() - c.len_utf8()]; } else { break }
        }
        (s.split_once("://").is_some_and(|x| !x.1.is_empty())).then(|| m.start()..m.start() + s.len())
    }).collect()
}
/// What a link at byte `at` of a line could be, the likeliest first: an address, else a path (in quotes it may hold
/// spaces). `code`: a source file, where a bare `name.rs` counts only in quotes (`a.b` is code there).
pub fn links_at(line: &str, at: usize, code: bool) -> Vec<(Range<usize>, String)> {
    if at > line.len() || !line.is_char_boundary(at) { return vec![] }
    if line.len() > 20_000 { let (mut a, mut b) = (at.saturating_sub(4000), (at + 4000).min(line.len())); while !line.is_char_boundary(a) { a += 1; } while !line.is_char_boundary(b) { b -= 1; } return links_at(&line[a..b], at - a, code).into_iter().map(|(r, t)| (r.start + a..r.end + a, t)).collect() }
    if let Some(r) = addresses(line).into_iter().find(|r| r.contains(&at)) { return vec![(r.clone(), line[r].to_string())] }
    let mut out: Vec<(Range<usize>, String)> = vec![];
    // inside quotes: the whole of it (Python's `File "x.py", line 12` too)
    for q in ['"', '\'', '`'] {
        let marks: Vec<usize> = line.match_indices(q).map(|m| m.0).collect();
        for w in marks.chunks(2) { if let [a, b] = w && *a < at && at <= *b && b > a {
            let s = &line[a + 1..*b];
            if !s.is_empty() && looks_like_path(s) {
                static LINE: OnceLock<Regex> = OnceLock::new();
                let place = LINE.get_or_init(|| Regex::new(r"^, line (\d+)").unwrap()).captures(&line[b + 1..]).map(|c| format!(":{}", &c[1])).unwrap_or_default();
                out.push((a + 1..*b, format!("{s}{place}")));
            }
        } }
    }
    let stop = |c: char| c.is_whitespace() || "\"'`<>()[]{}|,;=*".contains(c) || c.is_control() || ('\u{2500}'..='\u{257f}').contains(&c);
    let a = line[..at].char_indices().rev().find(|(_, c)| stop(*c)).map(|(i, c)| i + c.len_utf8()).unwrap_or(0);
    let mut b = line[at..].char_indices().find(|(_, c)| stop(*c)).map(|(i, _)| at + i).unwrap_or(line.len());
    if a >= b { return out }
    // TypeScript's `a.ts(12,5)`
    static PAREN: OnceLock<Regex> = OnceLock::new();
    if let Some(m) = PAREN.get_or_init(|| Regex::new(r"^\(\d+(?:,\s*\d+)?\)").unwrap()).find(&line[b..]) { b += m.end(); }
    let s = line[a..b].trim_end_matches(['.', ':', '!', '?', '…']);
    // (in code a bare name only counts in quotes: those are above)
    if at <= a + s.len() && looks_like_path(s) && (!code || s.contains('/')) && !out.iter().any(|x| x.1 == s) { out.push((a..a + s.len(), s.to_string())); }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    fn proj(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("tern-opener-{name}-{}", std::process::id())); let _ = std::fs::remove_dir_all(&d);
        for f in ["src/main.rs", "repo/src/deep.rs", "repo/my docs/a note.md", "a/mod.rs", "b/mod.rs", "docs/x.md", "docs/y:7.md"] { let p = d.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x\n").unwrap(); }
        d.to_string_lossy().to_string()
    }
    fn at(root: &str, t: &str) -> Found { resolve_here(&Ask { target: t.into(), root: root.into(), ..Default::default() }) }
    fn file(root: &str, f: &str, l: Option<u32>, c: Option<u32>) -> Found { Found { kind: Kind::File, paths: vec![format!("{root}/{f}")], line: l, col: c } }

    #[test]
    fn a_path_is_found_by_the_shared_rule() {
        let r = proj("rule");
        assert_eq!(at(&r, "src/main.rs"), file(&r, "src/main.rs", None, None));
        assert_eq!(at(&r, &format!("{r}/src/main.rs:12:5")), file(&r, "src/main.rs", Some(12), Some(5)), "an absolute path, with its place");
        for (t, l, c) in [("src/main.rs:3", Some(3), None), ("src/main.rs#L9-L12", Some(9), None), ("src/main.rs(4,2)", Some(4), Some(2)), ("@src/main.rs", None, None), ("./src/../src/main.rs", None, None), ("src/main.rs#usage", None, None), ("file:///nowhere/src/main.rs", None, None)] {
            let want = if t.starts_with("file:") { Found::default() } else { file(&r, "src/main.rs", l, c) };
            assert_eq!(at(&r, t), want, "{t}");
        }
        // a name that really holds ":7" is that file, not line 7
        assert_eq!(at(&r, "docs/y:7.md"), file(&r, "docs/y:7.md", None, None));
        // of a repository inside the project: found by how its path ends; with spaces, also as a link writes them
        assert_eq!(at(&r, "src/deep.rs:2"), file(&r, "repo/src/deep.rs", Some(2), None));
        assert_eq!(at(&r, "my%20docs/a%20note.md"), file(&r, "repo/my docs/a note.md", None, None));
        let many = at(&r, "mod.rs:8"); assert_eq!((many.kind, many.line, many.paths), (Kind::Many, Some(8), vec![format!("{r}/a/mod.rs"), format!("{r}/b/mod.rs")]));
        assert_eq!(at(&r, "repo/src/"), Found { kind: Kind::Dir, paths: vec![format!("{r}/repo/src")], ..Default::default() });
        assert_eq!(at(&r, "my docs"), Found { kind: Kind::Dir, paths: vec![format!("{r}/repo/my docs")], ..Default::default() });
        // a repository's own `/docs/x.md`; nothing at all; an absolute path is never searched for
        assert_eq!(at(&r, "/docs/x.md"), file(&r, "docs/x.md", None, None));
        for t in ["nope.rs", "/src/deep.rs", "", "eep.rs"] { assert_eq!(at(&r, t), Found::default(), "{t}"); }
        assert_eq!(resolve_here(&Ask { target: "deep.rs".into(), root: r.clone(), exact: true, ..Default::default() }), Found::default(), "the underline does not search");
        let _ = std::fs::remove_dir_all(&r);
    }
    #[test]
    fn the_place_it_was_written_comes_first_then_the_project_then_the_sessions_folders() {
        let (r, o) = (proj("order"), proj("order-out")); std::fs::write(format!("{o}/only.md"), "x").unwrap(); std::fs::create_dir_all(format!("{r}/repo/docs")).unwrap(); std::fs::write(format!("{r}/repo/docs/x.md"), "x").unwrap();
        let ask = |t: &str, near: &str| resolve_here(&Ask { target: t.into(), root: r.clone(), near: vec![near.into()], dirs: vec![o.clone()], ..Default::default() });
        assert_eq!(ask("docs/x.md", &format!("{r}/repo")), file(&r, "repo/docs/x.md", None, None));
        assert_eq!(ask("docs/x.md", &format!("{r}/src")), file(&r, "docs/x.md", None, None));
        assert_eq!(ask("only.md", &r), file(&o, "only.md", None, None), "a folder added to the session");
        // written in a worktree (`own`): its copy, from a folder in it too, and by how a path ends; else the project's
        let w = proj("order-wt"); std::fs::write(format!("{r}/src/main-only.rs"), "x").unwrap();
        let own = |t: &str| resolve_here(&Ask { target: t.into(), root: r.clone(), own: w.clone(), near: vec![format!("{w}/a")], ..Default::default() });
        for (t, f) in [("src/main.rs", "src/main.rs"), ("/docs/x.md", "docs/x.md"), ("src/deep.rs", "repo/src/deep.rs")] { assert_eq!(own(t), file(&w, f, None, None), "{t}"); }
        assert_eq!(own("src/main-only.rs"), file(&r, "src/main-only.rs", None, None)); assert_eq!(own("main-only.rs"), file(&r, "src/main-only.rs", None, None));
        let _ = std::fs::remove_dir_all(w);
        let h = std::env::var("HOME").unwrap(); assert_eq!(at(&r, "~").paths, vec![tidy(&h)]);
        for d in [r, o] { let _ = std::fs::remove_dir_all(d); }
    }
    /// The same rule for a project on another machine, asked over the link: every case, and a terminal's folder there.
    #[test]
    fn a_path_of_another_machine_is_found_there_by_the_same_rule() {
        use crate::core::remote::{self, testkit};
        let _g = testkit::LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let m = testkit::home("opener", "/usr/bin/false"); let (r, o) = (proj("far"), proj("far-out"));
        std::fs::write(format!("{o}/only.md"), "x").unwrap(); std::fs::write(format!("{o}/both.txt"), "x").unwrap(); std::fs::write(format!("{r}/both.txt"), "x").unwrap(); std::fs::write(format!("{r}/repo/src/both.txt"), "x").unwrap();
        let far = |p: &str| remote::join(&m.id, p);
        let ask = |t: &str| Ask { target: t.into(), root: far(&r), dirs: vec![far(&o)], ..Default::default() };
        let get = |a: Ask| resolve(&a).unwrap();
        // `~` is that machine's home; a file in it
        let home = std::env::var("HOME").unwrap(); let name = format!(".tern-opener-{}", std::process::id()); std::fs::write(format!("{home}/{name}"), "x").unwrap();
        let (h, hf) = (get(ask("~")), get(ask(&format!("~/{name}:3")))); let _ = std::fs::remove_file(format!("{home}/{name}"));
        assert_eq!((h.kind, h.paths), (Kind::Dir, vec![far(&tidy(&home))])); assert_eq!((hf.kind, hf.paths, hf.line), (Kind::File, vec![far(&tidy(&format!("{home}/{name}")))], Some(3)));
        // several fit; a folder; the project before the session's folders; a file only in those
        let many = get(ask("mod.rs:8")); assert_eq!((many.kind, many.line, many.paths), (Kind::Many, Some(8), vec![far(&format!("{r}/a/mod.rs")), far(&format!("{r}/b/mod.rs"))]));
        let d = get(ask("repo/src/")); assert_eq!((d.kind, d.paths), (Kind::Dir, vec![far(&format!("{r}/repo/src"))]));
        assert_eq!(get(ask("both.txt")).paths, [far(&format!("{r}/both.txt"))]); assert_eq!(get(ask("only.md")).paths, [far(&format!("{o}/only.md"))]);
        // a session's worktree there: its own copy first, also when found by how the path ends
        for t in ["src/main.rs", "src/deep.rs"] { let f = get(Ask { own: far(&o), near: vec![far(&o)], ..ask(t) }); assert!(f.kind == Kind::File && f.paths[0].starts_with(&far(&o)), "{t}: {f:?}"); }
        // a terminal there: the folder it was opened in, then the one its shell went to
        assert_eq!(get(Ask { near: vec![far(&format!("{r}/repo/src"))], ..ask("both.txt") }).paths, [far(&format!("{r}/repo/src/both.txt"))]);
        remote::pty_open("op-far", &far(&r), Some("cd repo/src && sleep 60; true".into()), 24, 80, None).unwrap();
        let t0 = std::time::Instant::now(); let want = [far(&format!("{r}/repo/src/both.txt"))];
        loop { let f = get(Ask { tid: "op-far".into(), near: vec![far(&r)], ..ask("both.txt") }); if f.paths == want { break } assert!(t0.elapsed().as_secs() < 20, "the shell's folder is not looked in: {f:?}"); std::thread::sleep(std::time::Duration::from_millis(50)); }
        remote::pty_kill("op-far"); remote::drop_link(&m.id); let _ = remote::take_ui();
        for d in [r, o, m.dir.to_string_lossy().to_string()] { let _ = std::fs::remove_dir_all(d); }
    }
    #[test]
    fn an_older_machine_opens_the_place_as_written() {
        let f = |t: &str, near: &[&str]| { let r = as_written(&Ask { target: t.into(), root: "/p".into(), near: near.iter().map(|x| x.to_string()).collect(), ..Default::default() }, "/h"); (r.paths[0].clone(), r.line) };
        assert_eq!(f("src/a.rs:3", &[]), ("/p/src/a.rs".into(), Some(3))); assert_eq!(f("b.md", &["/p/docs"]), ("/p/docs/b.md".into(), None)); assert_eq!(f("~/x.md", &[]), ("/h/x.md".into(), None)); assert_eq!(f("/q/a.rs", &[]), ("/q/a.rs".into(), None));
    }
    #[test]
    fn a_project_opened_through_a_link_keeps_its_own_name() {
        let r = proj("real"); let real = std::fs::canonicalize(&r).unwrap().to_string_lossy().to_string();
        let l = format!("{r}-link"); let _ = std::fs::remove_file(&l); std::os::unix::fs::symlink(&r, &l).unwrap();
        assert_eq!(at(&l, &format!("{real}/src/main.rs:3")), file(&l, "src/main.rs", Some(3), None), "the real path is the project's file");
        assert_eq!(at(&real, &format!("{l}/src/main.rs")), file(&real, "src/main.rs", None, None), "and the other way");
        let ask = Ask { target: "main.rs".into(), root: l.clone(), near: vec![format!("{real}/src")], ..Default::default() }; assert_eq!(resolve_here(&ask), file(&l, "src/main.rs", None, None));
        assert_eq!(in_roots(&real, &[&l]), l); assert_eq!(in_roots(&format!("{l}/gone.rs"), &[&l]), format!("{l}/gone.rs"));
        // another folder, one that only begins the same, and no project: as they are
        for (p, roots) in [("/usr/bin/env", vec![l.as_str()]), (l.as_str(), vec![r.as_str(), ""]), (l.as_str(), vec!["/", ""])] { let want = if roots[0] == r { r.clone() } else { p.to_string() }; assert_eq!(in_roots(p, &roots), want); }
        let _ = std::fs::remove_file(l); let _ = std::fs::remove_dir_all(r);
    }
    #[test]
    fn links_in_a_line() {
        let one = |l: &str, w: &str, code: bool| links_at(l, l.find(w).unwrap(), code).first().map(|x| (l[x.0.clone()].to_string(), x.1.clone()));
        let s = |a: &str| Some((a.to_string(), a.to_string()));
        assert_eq!(one("see (https://a.b/c_(d)?x=1). Then", "a.b", false), s("https://a.b/c_(d)?x=1"));
        assert_eq!(one("  --> src/ui/web.rs:109:75", "web", false), s("src/ui/web.rs:109:75"));
        assert_eq!(one("src/a.ts(12,5): error TS2304", "a.ts", false), s("src/a.ts(12,5)"));
        assert_eq!(one("at main.rs:10.", "main", false), s("main.rs:10"));
        assert_eq!(one("  File \"/srv/my app/x.py\", line 12, in f", "app", false), Some(("/srv/my app/x.py".into(), "/srv/my app/x.py:12".into())));
        assert_eq!(one("│ src/a.rs │", "src", false), s("src/a.rs"));
        // code: a member is not a file; a quoted name is
        assert_eq!(one("self.rs = foo.rs", "foo", true), None);
        assert_eq!(one("open('data.json')", "data", true), s("data.json"));
        for l in ["and then", "1.5", "a = b", "12:30"] { assert_eq!(links_at(l, 0, false), vec![], "{l}"); }
        assert_eq!(links_at("گزارش docs/گزارش.md", "گزارش docs/".len(), false).first().map(|x| x.1.clone()).as_deref(), Some("docs/گزارش.md"));
        let long = format!("{} src/a.rs", "x ".repeat(20_000)); assert_eq!(links_at(&long, long.len() - 3, false).first().map(|x| &long[x.0.clone()]), Some("src/a.rs"));
    }
    #[test]
    fn a_word_reads_as_a_path_or_not() {
        for y in ["src/a.rs", "main.rs:3", "~/x", "~/.zshrc", "../a/b", "./run", "Makefile", ".env", "a/b/", "/etc/hosts", "repo/src/my docs/a note.md", "src/Dockerfile", ".dev/review/FIX.md", "/Users/x/y z.md"] { assert!(looks_like_path(y), "{y}"); }
        for n in ["and/or", "application/json", "npm run build", "foo.bar", "/compact", "GET /api/users", "https://a.b/c.md", "feat/0.17.0", "x", "1.2.3", "cargo run --bin src/a.rs", "a.map(|x| x)"] { assert!(!looks_like_path(n), "{n}"); }
    }
    #[test]
    fn loopback_addresses() {
        for y in ["http://localhost:3000/x", "https://127.0.0.1", "http://0.0.0.0:80", "http://[::1]:5173/", "http://app.localhost/", "http://u:p@localhost/"] { assert!(is_loopback(y), "{y}"); }
        for n in ["http://localhost.evil.com/", "https://a.b/?u=http://localhost", "http://localhost@evil.com/", "http://10.0.0.1"] { assert!(!is_loopback(n), "{n}"); }
    }
    #[test]
    fn a_programs_folder_now() {
        let d = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let mut c = std::process::Command::new("/bin/sh").args(["-c", "sleep 20"]).current_dir(&d).spawn().unwrap();
        let got = cwd_of_pid(c.id()); let _ = c.kill(); let _ = c.wait();
        assert_eq!(got.as_deref(), Some(d.to_string_lossy().trim_end_matches('/')));
    }
}
