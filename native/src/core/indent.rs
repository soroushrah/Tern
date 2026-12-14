//! (0.9.1) The indentation a file uses, for a language helper's formatting (LSP `FormattingOptions`: Reformat on save
//! for Go, C, Java, Kotlin…): the project's `.editorconfig` first (as VS Code's EditorConfig support and JetBrains IDEs
//! read it), else what the file's own lines use (as VS Code's "Detect Indentation"), else 4 spaces.
//!
//! Pure (no files read here): the caller hands the `.editorconfig` texts it read where the project is (this machine,
//! or the other machine through `text_get`).

/// Tabs or spaces, and how wide one level is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Indent { pub tabs: bool, pub size: u32 }
impl Default for Indent { fn default() -> Self { Indent { tabs: false, size: 4 } } }

impl Indent {
    /// The LSP `FormattingOptions` for it.
    pub fn options(&self) -> serde_json::Value {
        serde_json::json!({"tabSize": self.size, "insertSpaces": !self.tabs, "trimTrailingWhitespace": true, "insertFinalNewline": true})
    }
}

/// What the file's lines use: tabs when more indented lines start with a tab than with spaces; with spaces, the most
/// common step between one line's indentation and the next (2, 4, 8…). None: nothing indented.
pub fn detect(text: &str) -> Option<Indent> {
    let (mut tab_lines, mut space_lines) = (0usize, 0usize);
    let mut steps = [0usize; 9];
    let mut prev = 0usize;
    for l in text.lines().take(10_000) {
        if l.trim().is_empty() { continue }
        let lead: &str = &l[..l.len() - l.trim_start_matches([' ', '\t']).len()];
        if lead.starts_with('\t') { tab_lines += 1; prev = 0; continue }
        let n = lead.len();
        // (a line of a block comment ` * ` is one space in, not a level)
        if n > 0 && !l.trim_start().starts_with('*') { space_lines += 1; }
        if l.trim_start().starts_with('*') { continue }
        let d = n.abs_diff(prev);
        if (2..=8).contains(&d) { steps[d] += 1; }
        prev = n;
    }
    if tab_lines == 0 && space_lines == 0 { return None }
    if tab_lines > space_lines { return Some(Indent { tabs: true, size: 4 }) }
    // the most common step; a tie goes to the smaller (4 and 8 both seen: 4)
    let size = (2..=8).max_by_key(|&d| (steps[d], std::cmp::Reverse(d))).filter(|&d| steps[d] > 0).unwrap_or(4);
    Some(Indent { tabs: false, size: size as u32 })
}

/// What `.editorconfig` files say for a file: `configs` from the nearest folder up (each: its folder and its text);
/// a file with `root = true` ends the search, as the EditorConfig rules say. (indent_style, indent_size).
pub fn editorconfig(configs: &[(String, String)], path: &str) -> (Option<bool>, Option<u32>) {
    let (mut tabs, mut size, mut tab_width) = (None, None, None);
    // the farthest first, so a nearer file's value wins
    let mut chain = vec![];
    for (dir, text) in configs { chain.push((dir, text)); if is_root(text) { break } }
    for (dir, text) in chain.into_iter().rev() {
        let rel = path.strip_prefix(dir.trim_end_matches('/')).map(|r| r.trim_start_matches('/')).unwrap_or(path);
        let mut on = false;
        for line in text.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') || l.starts_with(';') { continue }
            if l.starts_with('[') && l.ends_with(']') { on = section_matches(&l[1..l.len() - 1], rel); continue }
            if !on { continue }
            let Some((k, v)) = l.split_once('=') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim().to_ascii_lowercase());
            match k.as_str() {
                "indent_style" => tabs = match v.as_str() { "tab" => Some(true), "space" => Some(false), _ => None }.or(tabs),
                "indent_size" => { if v == "tab" { size = None; } else if let Ok(n) = v.parse::<u32>() { size = Some(n); } }
                "tab_width" => { if let Ok(n) = v.parse::<u32>() { tab_width = Some(n); } }
                _ => {}
            }
        }
    }
    let size = size.or(tab_width).filter(|n| (1..=16).contains(n));
    (tabs, size)
}
fn is_root(text: &str) -> bool {
    for line in text.lines() {
        let l = line.trim();
        if l.starts_with('[') { return false }
        if let Some((k, v)) = l.split_once('=') { if k.trim().eq_ignore_ascii_case("root") && v.trim().eq_ignore_ascii_case("true") { return true } }
    }
    false
}
/// An EditorConfig section (`*`, `*.go`, `*.{c,h}`, `Makefile`, `src/**.java`, `[*.{js,py}]`) against a path relative
/// to the file's folder. A pattern without `/` matches the file's name in any folder.
fn section_matches(pat: &str, rel: &str) -> bool {
    for p in expand_braces(pat) {
        let ok = if p.contains('/') { glob(p.trim_start_matches('/'), rel) } else { glob(&p, rel.rsplit('/').next().unwrap_or(rel)) };
        if ok { return true }
    }
    false
}
fn expand_braces(p: &str) -> Vec<String> {
    let (Some(a), Some(b)) = (p.find('{'), p.find('}')) else { return vec![p.to_string()] };
    if b < a { return vec![p.to_string()] }
    let (pre, mid, post) = (&p[..a], &p[a + 1..b], &p[b + 1..]);
    mid.split(',').flat_map(|m| expand_braces(&format!("{pre}{m}{post}"))).collect()
}
/// `*` (not across `/`), `**` (across), `?`, everything else as it is.
fn glob(p: &str, s: &str) -> bool {
    let (p, s): (Vec<char>, Vec<char>) = (p.chars().collect(), s.chars().collect());
    fn m(p: &[char], s: &[char]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some('*') if p.get(1) == Some(&'*') => (0..=s.len()).any(|i| m(&p[2..], &s[i..])),
            Some('*') => (0..=s.len()).take_while(|&i| i == 0 || s[i - 1] != '/').any(|i| m(&p[1..], &s[i..])),
            Some('?') => !s.is_empty() && s[0] != '/' && m(&p[1..], &s[1..]),
            Some(c) => s.first() == Some(c) && m(&p[1..], &s[1..]),
        }
    }
    m(&p, &s)
}

/// The folders whose `.editorconfig` count for a file: its folder up to the project's root (nearest first).
pub fn config_dirs(root: &str, path: &str) -> Vec<String> {
    let root = root.trim_end_matches('/');
    let mut out = vec![];
    let mut d = path.rsplit_once('/').map(|x| x.0).unwrap_or("");
    while d.len() >= root.len() && d.starts_with(root) {
        out.push(d.to_string());
        if d == root { break }
        match d.rsplit_once('/') { Some((up, _)) => d = up, None => break }
    }
    out
}

/// The indentation for a file: `.editorconfig` (read with `read`, a folder's file or None), else the file's own lines,
/// else 4 spaces. An `.editorconfig` that names only the style takes the width from the file.
pub fn for_file(root: &str, path: &str, text: &str, read: impl Fn(&str) -> Option<String>) -> Indent {
    let configs: Vec<(String, String)> = config_dirs(root, path).into_iter().filter_map(|d| read(&format!("{d}/.editorconfig")).map(|t| (d, t))).collect();
    let (tabs, size) = editorconfig(&configs, path);
    let seen = detect(text).unwrap_or_default();
    Indent { tabs: tabs.unwrap_or(seen.tabs), size: size.unwrap_or(seen.size) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn indentation_is_read_from_the_file() {
        assert_eq!(detect("func main() {\n\tif x {\n\t\ty()\n\t}\n}\n"), Some(Indent { tabs: true, size: 4 }));
        assert_eq!(detect("class A {\n  void f() {\n    g();\n  }\n}\n"), Some(Indent { tabs: false, size: 2 }));
        assert_eq!(detect("class A {\n    void f() {\n        g();\n    }\n}\n"), Some(Indent { tabs: false, size: 4 }));
        // a block comment's ` * ` lines are not a level
        assert_eq!(detect("/**\n * doc\n */\nint f() {\n    return 1;\n}\n"), Some(Indent { tabs: false, size: 4 }));
        assert_eq!(detect("a\nb\n"), None);
    }
    #[test]
    fn editorconfig_wins_and_the_nearest_value_counts() {
        let root = ("/p".to_string(), "root = true\n[*]\nindent_style = space\nindent_size = 4\n[*.{c,h}]\nindent_style = tab\n[Makefile]\nindent_style = tab\n".to_string());
        let near = ("/p/src/kt".to_string(), "[*.kt]\nindent_size = 2\n".to_string());
        assert_eq!(editorconfig(&[near.clone(), root.clone()], "/p/src/kt/A.kt"), (Some(false), Some(2)));
        assert_eq!(editorconfig(&[root.clone()], "/p/lib/x.c"), (Some(true), Some(4)));
        assert_eq!(editorconfig(&[root.clone()], "/p/Makefile"), (Some(true), Some(4)));
        // a file above a `root = true` one does not count
        let above = ("/".to_string(), "[*]\nindent_size = 8\n".to_string());
        assert_eq!(editorconfig(&[root.clone(), above], "/p/a.go"), (Some(false), Some(4)));
        // paths with a folder
        assert_eq!(editorconfig(&[("/p".into(), "[src/**.java]\nindent_size = 3\n".into())], "/p/src/a/B.java").1, Some(3));
        assert_eq!(editorconfig(&[("/p".into(), "[src/**.java]\nindent_size = 3\n".into())], "/p/test/B.java").1, None);
        // indent_size = tab: the tab width
        assert_eq!(editorconfig(&[("/p".into(), "[*]\nindent_style = tab\nindent_size = tab\ntab_width = 8\n".into())], "/p/a.c"), (Some(true), Some(8)));
    }
    /// Reformat on save used to send 4 spaces for every file (a 2-space Kotlin file or a tab-indented C file was
    /// reindented): now the file's own indentation, or .editorconfig's.
    #[test]
    fn formatting_options_follow_the_file_and_editorconfig() {
        let none = |_: &str| None;
        let o = for_file("/p", "/p/A.kt", "class A {\n  fun f() {\n    g()\n  }\n}\n", none).options();
        assert_eq!((o["tabSize"].as_u64(), o["insertSpaces"].as_bool()), (Some(2), Some(true)));
        let o = for_file("/p", "/p/a.c", "int f() {\n\treturn 1;\n}\n", none).options();
        assert_eq!(o["insertSpaces"].as_bool(), Some(false));
        let cfg = |p: &str| (p == "/p/.editorconfig").then(|| "[*.java]\nindent_style = space\nindent_size = 3\n".to_string());
        let o = for_file("/p", "/p/src/A.java", "class A {\n\tint x;\n}\n", cfg).options();
        assert_eq!((o["tabSize"].as_u64(), o["insertSpaces"].as_bool()), (Some(3), Some(true)));
        assert_eq!(config_dirs("/p", "/p/src/a/B.java"), vec!["/p/src/a", "/p/src", "/p"]);
        assert_eq!(for_file("/p", "/p/x.go", "", none), Indent { tabs: false, size: 4 }, "nothing to go by: 4 spaces, as before");
    }
}
