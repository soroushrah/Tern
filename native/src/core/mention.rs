//! (0.18.2) Files that go to Claude with a message, by their path: `@"/a/b c.pdf" @"/d.csv" the words`, first in the
//! message and quoted, the form Claude Code itself reads (a name may have spaces). Read back the same way, so a message
//! shows its files as files wherever it is shown or taken back.

/// Can a path stand in the quoted form.
fn plain(path: &str) -> bool { !path.contains(['"', '\n', '\r', '\u{2028}', '\u{2029}']) }
/// A file named inside a message (the @ menu): quoted only when its name needs it.
pub fn inline(path: &str) -> String { if path.contains(|c: char| c.is_whitespace()) && plain(path) { format!("@\"{path}\"") } else { format!("@{path}") } }
/// The message with its files. A command (`/name …`) keeps its place: the files are its last words.
pub fn with(text: &str, files: &[String]) -> String {
    if files.is_empty() { return text.to_string() }
    let (ok, odd): (Vec<&String>, Vec<&String>) = files.iter().partition(|f| plain(f));
    let list = ok.iter().map(|f| format!("@\"{f}\"")).collect::<Vec<_>>().join(" ");
    // (a quote or a line break in a name: said in words, Claude reads the file by it)
    let odd: String = odd.iter().map(|f| format!("\nFile: {f:?}")).collect();
    let text = text.trim_end();
    let body = if text.starts_with('/') { format!("{text} {list}") } else if list.is_empty() { text.to_string() } else { format!("{list} {text}") };
    format!("{}{odd}", body.trim_end())
}
/// The files at a message's start, and its words.
pub fn split(text: &str) -> (Vec<String>, &str) {
    let (mut out, mut rest) = (vec![], text);
    while let Some(r) = rest.strip_prefix("@\"") {
        let Some(e) = r.find(['"', '\n']).filter(|e| r[*e..].starts_with('"') && *e > 0) else { break };
        let after = &r[e + 1..];
        if !(after.is_empty() || after.starts_with([' ', '\n'])) { break }
        out.push(r[..e].to_string()); rest = after.strip_prefix(' ').unwrap_or(after);
    }
    (out, rest)
}
/// Its words, for a title or one line: the files' names when it has none.
pub fn words(text: &str) -> String {
    let (f, rest) = split(text);
    if !rest.trim().is_empty() || f.is_empty() { rest.to_string() } else { f.iter().map(|p| p.rsplit('/').next().unwrap_or(p)).collect::<Vec<_>>().join(", ") }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn files_go_first_quoted_and_are_read_back() {
        let f: Vec<String> = ["/a/b c.pdf", "/x/ünï (1) & 'co'.csv"].iter().map(|s| s.to_string()).collect();
        let m = with("read these\n\nplease", &f);
        assert_eq!(m, "@\"/a/b c.pdf\" @\"/x/ünï (1) & 'co'.csv\" read these\n\nplease");
        assert_eq!(split(&m), (f.clone(), "read these\n\nplease"));
        assert_eq!(split(&with("", &f)), (f.clone(), "")); assert_eq!(words(&with("", &f)), "b c.pdf, ünï (1) & 'co'.csv"); assert_eq!(words(&m), "read these\n\nplease");
        // no files: the text as it is; a command stays a command
        assert_eq!(with(" as typed ", &[]), " as typed "); assert_eq!(with("/review now", &f[..1]), "/review now @\"/a/b c.pdf\"");
        // what only looks like one is text
        for t in ["@\"\" x", "@\"a", "@\"a\nb\" c", "@\"a\"b", "@a.py hi", "say @\"/a b\" there", ""] { assert_eq!(split(t), (vec![], t), "{t:?}"); }
        assert!(with("hi", &["/a/x\"y\nz".into()]).starts_with("hi\nFile: \"/a/x"));
        assert_eq!((inline("src/a.rs"), inline("my docs/a note.md")), ("@src/a.rs".into(), "@\"my docs/a note.md\"".into()));
    }
}
