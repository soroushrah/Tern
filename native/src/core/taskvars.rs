//! `${…}` in a project's Run tasks (0.18.1). There are two kinds, told apart by the name alone:
//!
//! - the names an editor defines (`${workspaceFolder}`, `${file}`, `${env:NAME}`, …: a fixed list). No shell knows them,
//!   so `rm -rf ${fileDirname}/build` would be `rm -rf /build`: Tern puts them in, wherever they stand (in quotes, a
//!   here-document), or does not run the task and says why. Only `file` and `cwd` may be
//!   the command's own, behind the place where it sets them (`for file in *; do echo ${file}`: see `Own`);
//! - every other one is the shell's and goes to it as it is written, as in a terminal: a name that is not set is empty,
//!   and `${out:?}` stops there. A shell's text is never judged here.
//!
//! What is put in stays one word, whatever quotes it stands in (a folder's name may have spaces). `\${name}` is left as
//! written.
use std::collections::HashSet;

/// Where a task's `${…}` stand. `set`: variables the task gives itself (its `env`).
pub struct Vars<'a> { pub root: &'a str, pub set: HashSet<&'a str> }

/// The names editors define.
const NAMES: [&str; 23] = ["projectFolder", "workspaceFolder", "workspaceFolderBasename", "workspaceRoot", "workspaceRootFolderName", "cwd", "userHome", "file", "fileWorkspaceFolder", "fileWorkspaceFolderBasename",
    "relativeFile", "relativeFileDirname", "fileBasename", "fileBasenameNoExtension", "fileExtname", "fileDirname", "fileDirnameBasename", "lineNumber", "columnNumber", "selectedText", "execPath", "pathSeparator", "defaultBuildTask"];
/// … and those with something behind a colon (`${env:NAME}`).
const KINDS: [&str; 5] = ["env", "config", "input", "command", "extensionInstallFolder"];

enum Is { /** this text */ Text(String), /** the shell's variable of this name */ Env(String), /** the shell's, or no variable: as written */ Shell }

/// A word for the shell, quoted when it must be.
pub fn quote(s: &str) -> String { if s.is_empty() || s.chars().any(|c| c.is_whitespace() || "\"'$`\\|&;<>()*?!#~{}[]".contains(c)) { format!("'{}'", s.replace('\'', "'\\''")) } else { s.to_string() } }
fn word(c: char) -> bool { c.is_ascii_alphanumeric() || c == '_' }
fn escaped(v: &str, signs: &str) -> String { let mut out = String::new(); for c in v.chars() { if signs.contains(c) { out.push('\\'); } out.push(c); } out }

/// The only names of the list a command may use as a variable of its own.
const COMMON: [&str; 2] = ["file", "cwd"];
/// Where in a command `${file}` and `${cwd}` are its own variables: behind `for file in …;`, `read file` or `file=…` (at the
/// start of a command, or after `export` and the like), up to the end of what it was set in (quotes, brackets, a loop).
/// Everywhere else they are Tern's, also inside a value given to them (`cwd=${cwd}/web`): put in or refused, never empty.
#[derive(Default)]
struct Own { from: Vec<(String, std::ops::Range<usize>)>, not: Vec<(String, std::ops::Range<usize>)> }
impl Own {
    fn of(s: &str) -> Own { let mut o = Own::default(); if COMMON.iter().any(|n| s.contains(&format!("${{{n}"))) { o.scan(s, 0, None); } o }
    fn has(&self, name: &str, at: usize) -> bool { let on = |v: &[(String, std::ops::Range<usize>)]| v.iter().any(|(n, r)| n == name && r.contains(&at)); on(&self.from) && !on(&self.not) }
    /// The commands from `i` to `close` (or the end); where they end.
    fn scan(&mut self, s: &str, mut i: usize, close: Option<char>) -> usize {
        // (words: the text and where it stands; set: a name and from where, dropped with the loop it was set in)
        let (mut words, mut word): (Vec<(String, std::ops::Range<usize>)>, Option<(String, usize)>) = (vec![], None);
        let (mut set, mut loops, mut piped, mut docs): (Vec<(String, usize)>, Vec<usize>, bool, Vec<Doc>) = (vec![], vec![], false, vec![]);
        loop {
            let (rest, c) = (&s[i..], s[i..].chars().next());
            let stop = c.is_none() || c == close;
            let ends = stop || rest.starts_with([';', '&', '|', '\n', ')']);
            if ends || rest.starts_with(char::is_whitespace) || rest.starts_with("\\\n") { if let Some((w, from)) = word.take() { words.push((w, from..i)); } }
            if ends {
                self.command(&std::mem::take(&mut words), i, piped, &mut set, &mut loops);
                if stop { for (n, from) in set { self.from.push((n, from..i)); } return i }
                piped = rest.starts_with('|') && !rest.starts_with("||");
            }
            let fresh = word.is_none();
            let mut put = |t: &str| word.get_or_insert((String::new(), i)).0.push_str(t);
            i += match c.unwrap_or(' ') {
                '\n' if !docs.is_empty() => { let mut n = 1; for d in docs.drain(..) { n = (n + d.text(&rest[n.min(rest.len())..])).min(rest.len()); n += rest[n..].find('\n').unwrap_or(rest.len() - n); } n }
                _ if rest.starts_with("&&") || rest.starts_with("||") || rest.starts_with("|&") || rest.starts_with("\\\n") => 2,
                ';' | '&' | '|' | ')' => 1,
                c if c.is_whitespace() => c.len_utf8(),
                '\\' => { let n = rest[1..].chars().next().map_or(0, char::len_utf8); put(&rest[..1 + n]); 1 + n }
                '\'' => { put("'"); let n = rest[1..].find('\'').unwrap_or(rest.len() - 1); self.scan(&s[..i + 1 + n], i + 1, None); n + 2 }
                '$' if rest.starts_with("$'") => { put("'"); let mut skip = false; rest[2..].find(|c| { let end = c == '\'' && !skip; skip = c == '\\' && !skip; end }).map_or(rest.len(), |n| n + 3) }
                '"' => {
                    put("\""); let mut k = i + 1;
                    while let Some(c) = s[k..].chars().next().filter(|c| *c != '"') {
                        k = if c == '\\' { k + 1 + s[k + 1..].chars().next().map_or(0, char::len_utf8) } else if s[k..].starts_with("$(") { self.scan(s, k + 2, Some(')')) + 1 } else if c == '`' { self.scan(s, k + 1, Some('`')) + 1 } else { k + c.len_utf8() }.min(s.len());
                    }
                    k + 1 - i
                }
                '`' => { put("`"); self.scan(s, i + 1, Some('`')) + 1 - i }
                '(' => { put("("); self.scan(s, i + 1, Some(')')) + 1 - i }
                '$' if rest.starts_with("${") => { put("$"); param_end(rest).unwrap_or(2) }
                '#' if fresh => rest.find('\n').unwrap_or(rest.len()),
                '<' if rest.starts_with("<<<") => { put("<<<"); 3 }
                '<' if rest.starts_with("<<") => { put("<<"); let (d, n) = Doc::begins(rest); docs.extend(d); n }
                c => { put(c.encode_utf8(&mut [0; 4])); c.len_utf8() }
            };
            i = i.min(s.len());
        }
    }
    /// One command, which ends at `end`: the names it sets.
    fn command(&mut self, words: &[(String, std::ops::Range<usize>)], end: usize, piped: bool, set: &mut Vec<(String, usize)>, loops: &mut Vec<usize>) {
        let (mut words, mut of_loop) = (words, false);
        while let Some((w, _)) = words.first() { match w.as_str() { "do" | "then" | "else" | "elif" | "if" | "!" | "{" | "time" => {} "while" | "until" => { loops.push(set.len()); of_loop = true; } _ => break } words = &words[1..]; }
        let common = |w: &str| COMMON.contains(&w).then(|| w.to_string());
        let value = |w: &(String, std::ops::Range<usize>)| w.0.split_once('=').map(|(n, _)| n.trim_end_matches('+').to_string()).filter(|n| !n.is_empty() && n.chars().all(word) && !n.starts_with(|c: char| c.is_ascii_digit())).map(|n| (n, w.1.clone()));
        let first = words.iter().take_while(|w| value(w).is_some()).count();
        for v in words[..first].iter().filter_map(value).filter(|v| common(&v.0).is_some()) { self.not.push(v); }
        // (behind a pipe it is set in a shell of its own, but for a loop's own words)
        let here = !piped || of_loop;
        match words.get(first).map(|w| w.0.as_str()) {
            // (`cwd=x node a.js` sets it for that program only)
            None => if here { set.extend(words.iter().filter_map(value).filter(|v| common(&v.0).is_some()).map(|(n, at)| (n, at.end))); },
            Some("done") => if let Some(n) = loops.pop() { for (n, from) in set.drain(n..) { self.from.push((n, from..end)); } },
            Some("for" | "select") if first == 0 => { loops.push(set.len()); if words.get(2).is_some_and(|w| w.0 == "in") { set.extend(common(&words[1].0).map(|n| (n, end))); } }
            Some("read") if here => {
                let mut skip = false;
                for (w, _) in &words[first + 1..] { if std::mem::take(&mut skip) { continue } if w.starts_with('-') { skip = w.ends_with(['p', 'd', 'n', 'N', 't', 'u', 'i', 'k']); continue } if w.starts_with('<') { break } set.extend(common(w).map(|n| (n, end))); }
            }
            Some("export" | "local" | "declare" | "readonly" | "typeset") => for v in words[first + 1..].iter().filter_map(value).filter(|v| common(&v.0).is_some()) { if here { set.push((v.0.clone(), v.1.end)); } self.not.push(v); },
            _ => {}
        }
    }
}
/// A here-document: the line that ends it, whether that stands in quotes, `<<-`.
struct Doc { end: String, quoted: bool, dash: bool }
impl Doc {
    /// The one that `<<END` begins, and the length of that.
    fn begins(rest: &str) -> (Option<Doc>, usize) {
        let dash = rest[2..].starts_with('-'); let from = 2 + dash as usize; let from = from + (rest[from..].len() - rest[from..].trim_start_matches([' ', '\t']).len());
        let take = from + rest[from..].find(|c: char| c.is_whitespace() || ";&|()<>".contains(c)).unwrap_or(rest.len() - from);
        let raw = &rest[from..take]; let end: String = raw.chars().filter(|c| !"'\"\\".contains(*c)).collect();
        ((!end.is_empty()).then(|| Doc { end, quoted: raw.contains(['\'', '"', '\\']), dash }), take)
    }
    /// The length of its text, which `s` begins with.
    fn text(&self, s: &str) -> usize { s.split('\n').take_while(|l| (if self.dash { l.trim_start_matches('\t') } else { l }) != self.end).map(|l| l.len() + 1).sum::<usize>().min(s.len()) }
}

/// Where in a command something is put in: only how it is written there depends on it.
#[derive(Clone, Copy, PartialEq)]
enum In { /** outside quotes, up to this sign (`$( … )`, backquotes); true: a sum, `(( … ))` */ Open(Option<char>, bool), Double, Single, /** `$'…'` */ Ansi, /** `# …` */ Note }

impl Vars<'_> {
    fn known(&self, name: &str) -> Option<String> {
        let root = match self.root.trim_end_matches('/') { "" => self.root, r => r };
        Some(match name {
            "projectFolder" | "workspaceFolder" | "workspaceRoot" | "cwd" => root.to_string(),
            "workspaceFolderBasename" | "workspaceRootFolderName" => root.rsplit('/').next().unwrap_or("").to_string(),
            "userHome" => crate::core::lsp_recipes::home(),
            "pathSeparator" => "/".into(),
            _ => return None,
        })
    }
    /// The `${…}` that `s` starts with, and its length (0: as written). `own`: whether the shell has this name.
    fn at(&self, s: &str, own: impl Fn(&str) -> bool) -> Result<(Is, usize), String> {
        let Some(body) = s.strip_prefix("${") else { return Ok((Is::Shell, 0)) };
        if body.starts_with("/}") { return Ok((Is::Text("/".into()), 4)) }
        let name = &body[..body.find(|c| !word(c)).unwrap_or(body.len())]; let rest = &body[name.len()..];
        let n = rest.find('}').map(|i| name.len() + i + 3).unwrap_or(s.len());
        let no = |why: &str| Err(format!("Tern cannot fill in {} in a task{why}", &s[..n]));
        if let Some(what) = rest.strip_prefix(':').filter(|w| KINDS.contains(&name) && w.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_' || c == '}')) {
            let v = &what[..what.find('}').unwrap_or(what.len())];
            return if name == "env" && !v.is_empty() && v.chars().all(word) { Ok((Is::Env(v.to_string()), n)) } else { no("") }
        }
        if !NAMES.contains(&name) || self.set.contains(name) || own(name) { return Ok((Is::Shell, 0)) }
        if rest.starts_with('}') { return match self.known(name) { Some(v) if !v.is_empty() => Ok((Is::Text(v), n)), Some(_) => no(": it is empty"), None => no("") } }
        // (`${projectFolder%/}` would be empty in the shell; `${file.name}` is a script's)
        if rest.starts_with([':', '-', '=', '?', '+', '%', '#', '/', '^', ',', '[', '@']) { no("") } else { Ok((Is::Shell, 0)) }
    }
    /// Text with its `${…}` put in as `put` writes them.
    fn text(&self, s: &str, own: &dyn Fn(&str, usize) -> bool, put: &dyn Fn(Is) -> Result<String, String>) -> Result<String, String> {
        let (mut out, mut i) = (String::new(), 0);
        while let Some(c) = s[i..].chars().next() {
            if c == '\\' { out.push(c); i += 1; if let Some(n) = s[i..].chars().next() { out.push(n); i += n.len_utf8(); } continue }
            match self.at(&s[i..], |n| own(n, i))? { (Is::Shell, _) => { out.push(c); i += c.len_utf8(); } (is, n) => { out.push_str(&put(is)?); i += n; } }
        }
        Ok(out)
    }
    /// A command with its `${…}` put in. Its quotes are followed only to write what is put in as one word there.
    pub fn command(&self, s: &str) -> Result<String, String> {
        let own = Own::of(s);
        let (mut out, mut i) = (String::with_capacity(s.len()), 0);
        let mut on = vec![In::Open(None, false)];
        let mut docs: Vec<Doc> = vec![]; // (here-documents begun on this line)
        while let Some(c) = s[i..].chars().next() {
            let (rest, now) = (&s[i..], *on.last().unwrap_or(&In::Open(None, false)));
            // (a quote ends single quotes, whatever stands before it)
            if c == '\\' && now != In::Note { out.push(c); i += 1; if let Some(n) = s[i..].chars().next().filter(|n| now != In::Single || *n != '\'') { out.push(n); i += n.len_utf8(); } continue }
            if c == '\n' && matches!(now, In::Open(..)) && !docs.is_empty() {
                // the text of here-documents: up to the line that is its end, and without quotes
                for doc in docs.drain(..) {
                    let quoted = doc.quoted;
                    out.push('\n'); i = (i + 1).min(s.len());
                    let n = doc.text(&s[i..]);
                    out.push_str(&self.text(&s[i..i + n], &|name, at| own.has(name, i + at), &|is| match is {
                        Is::Text(v) => Ok(if quoted { v } else { escaped(&v, "\\$`") }), Is::Env(v) if !quoted => Ok(format!("${{{v}}}")),
                        Is::Env(v) => Err(format!("Tern cannot fill in ${{env:{v}}} in a here-document whose end is in quotes")), Is::Shell => Ok(String::new()) })?);
                    i += n; let line = s[i..].split('\n').next().unwrap_or(""); out.push_str(line); i += line.len();
                }
                continue
            }
            let (is, n) = self.at(rest, |name| own.has(name, i))?;
            let mut take = 1;
            match (is, now) {
                (Is::Text(v), In::Open(..) | In::Note) => out.push_str(&quote(&v)),
                (Is::Text(v), In::Double) => out.push_str(&escaped(&v, "\\\"$`")),
                (Is::Text(v), In::Single) => out.push_str(&v.replace('\'', "'\\''")),
                (Is::Text(v), In::Ansi) => out.push_str(&escaped(&v, "\\'")),
                (Is::Env(v), In::Single) => out.push_str(&format!("'\"${{{v}}}\"'")),
                (Is::Env(v), In::Ansi) => out.push_str(&format!("'\"${{{v}}}\"$'")),
                (Is::Env(v), _) => out.push_str(&format!("${{{v}}}")),
                (Is::Shell, In::Single | In::Ansi) => if c == '\'' { on.pop(); },
                (Is::Shell, In::Note) => if c == '\n' { on.pop(); continue },
                (Is::Shell, In::Double) => match c { '"' => { on.pop(); } '`' => on.push(In::Open(Some('`'), false)), '$' if rest.starts_with("$(") => { on.push(In::Open(Some(')'), false)); take = 2; } _ => {} },
                (Is::Shell, In::Open(close, sum)) => {
                    let begins = s[..i].chars().next_back().is_none_or(|p| p.is_whitespace() || ";&|()`".contains(p));
                    match c {
                        _ if Some(c) == close => { on.pop(); }
                        '\'' => on.push(In::Single), '"' => on.push(In::Double), '`' => on.push(In::Open(Some('`'), false)),
                        '$' if rest.starts_with("$'") => { on.push(In::Ansi); take = 2; }
                        '(' => on.push(In::Open(Some(')'), sum || s[..i].ends_with('('))),
                        '#' if begins => on.push(In::Note),
                        '<' if rest.starts_with("<<<") => take = 3,
                        '<' if rest.starts_with("<<") && !sum => {
                            let (doc, n) = Doc::begins(rest); docs.extend(doc); take = n;
                        }
                        _ => {}
                    }
                }
            }
            if n > 0 { i += n; continue }
            let take = take.max(c.len_utf8()).min(s.len() - i); out.push_str(&s[i..i + take]); i += take;
        }
        Ok(out)
    }
    /// A folder or a value of `env` as one word of the shell: `pre` before it when it is no absolute path.
    pub fn one(&self, s: &str, pre: &str) -> Result<String, String> {
        // (text, whether it is the shell's variable)
        let (mut parts, mut i): (Vec<(String, bool)>, usize) = (vec![(String::new(), false)], 0);
        while let Some(c) = s[i..].chars().next() {
            let (is, mut n) = self.at(&s[i..], |_| false)?;
            let shells = match is {
                Is::Text(v) => { parts.last_mut().unwrap().0.push_str(&v); i += n; continue }
                Is::Env(v) => format!("${{{v}}}"),
                // `${port}`, `${port:-80}`: to its own `}`, with what stands in it
                Is::Shell if s[i..].strip_prefix("${").is_some_and(|b| b.starts_with(|c: char| word(c) && !c.is_ascii_digit()) && b.trim_start_matches(word).starts_with(['}', ':', '-', '=', '?', '+', '%', '#', '/', '^', ',', '[', '@'])) => {
                    n = param_end(&s[i..]).ok_or_else(|| format!("{} has no }}", &s[i..]))?;
                    let t = self.text(&s[i + 2..i + n - 1], &|_, _| false, &|is| Ok(match is { Is::Text(v) => escaped(&v, "\\\"$`}"), Is::Env(v) => format!("${{{v}}}"), Is::Shell => String::new() }))?;
                    format!("${{{t}}}")
                }
                Is::Shell => { parts.last_mut().unwrap().0.push(c); i += c.len_utf8(); continue }
            };
            parts.push((shells, true)); parts.push((String::new(), false)); i += n;
        }
        if !(parts[0].0.starts_with('/') || parts[0].0.is_empty() && parts.len() > 1) { parts[0].0.insert_str(0, pre); }
        if parts.len() == 1 { return Ok(quote(&parts[0].0)) }
        Ok(parts.into_iter().filter(|p| !p.0.is_empty()).map(|(t, shell)| if shell { format!("\"{t}\"") } else { quote(&t) }).collect())
    }
}
/// Where the `${…}` that `s` starts with ends (behind its own `}`).
fn param_end(s: &str) -> Option<usize> {
    let (mut open, mut skip) = (0, false);
    for (i, c) in s.char_indices() {
        if skip { skip = false; continue }
        match c { '\\' => skip = true, '{' if s[..i].ends_with('$') => open += 1, '}' => { open -= 1; if open == 0 { return Some(i + 1) } } _ => {} }
    }
    None
}
/// A command line another machine's Tern made: one that may still have a `${name}` in it (an older Tern put none in) is
/// filled in or refused here, as one of this machine is.
pub fn checked(root: &str, command: &str) -> String {
    if !command.contains("${") || refused(command).is_some() { return command.to_string() }
    Vars { root, set: HashSet::new() }.command(command).unwrap_or_else(|why| refusal(&why))
}

/// What stands for a task that is not run: a command that only says why and fails, so whatever would run it (a tab, a
/// chain, an older Tern) stops there. `refused` gives the reason again.
pub fn refusal(why: &str) -> String { format!("{{ echo 'Not run: {}' >&2; false; }}", why.replace('\'', "'\\''").replace('\n', " ")) }
pub fn refused(command: &str) -> Option<String> { command.strip_prefix("{ echo 'Not run: ").and_then(|c| c.strip_suffix("' >&2; false; }")).map(|w| w.replace("'\\''", "'")) }

#[cfg(test)]
mod tests {
    use super::*;
    fn vars(root: &str) -> Vars<'_> { Vars { root, set: HashSet::new() } }
    fn cmd(root: &str, c: &str) -> Result<String, String> { vars(root).command(c) }

    /// (0.18.1) `rm -rf ${workspaceFolder}/dist` in `.tern/tasks.json` was `rm -rf /dist`.
    #[test]
    fn every_name_of_the_projects_folder_is_known() {
        for n in ["projectFolder", "workspaceFolder", "workspaceRoot", "cwd"] { assert_eq!(cmd("/p/shop/", &format!("rm -rf ${{{n}}}/dist")).unwrap(), "rm -rf /p/shop/dist"); }
        assert_eq!(cmd("/p/shop", "echo ${workspaceFolderBasename}${/}a${pathSeparator}b").unwrap(), "echo shop/a/b");
        assert_eq!(cmd("/p/shop", "x ${userHome}/y").unwrap(), format!("x {}/y", quote(&crate::core::lsp_recipes::home())));
    }
    /// A folder's name with spaces or signs stays one word, in any quotes: checked with a real shell.
    #[test]
    fn a_folder_with_spaces_is_one_word() {
        let root = "/p/it's my $HOME \"x\"";
        for c in ["printf '[%s]' ${projectFolder}/dist", "printf '[%s]' \"${projectFolder}/dist\"", "printf '[%s]' '${projectFolder}/dist'"] {
            let o = std::process::Command::new("/bin/sh").args(["-c", &cmd(root, c).unwrap()]).output().unwrap();
            assert_eq!(String::from_utf8_lossy(&o.stdout), format!("[{root}/dist]"), "{c}");
        }
    }
    /// A name an editor defines is put in or the task is not run, wherever it stands: no shell knows it.
    #[test]
    fn an_editors_name_is_filled_in_or_refused() {
        for c in ["rm -rf ${fileDirname}/build", "bash -c 'rm -rf ${fileDirname}/build'", "rm -rf \"${file}\"", "x ${config:out.dir}/a", "x ${input:name}", "x '${command:pick}'", "x ${workspaceFolder:api}/a", "x ${projectFolder%/}", "x ${env:}", "x ${relativeFile} ${lineNumber}", "cat <<'EOF'\n${file}\nEOF", "cat <<'EOF'\n${env:A}\nEOF",
            "x \"$(cat ${selectedText})\"", "rm -rf ${file}/x && vite build --file=dist", "x --args=\"a file=1\"; rm -rf ${file}/x", "echo file; rm -rf ${file}/x", "[ \"$a\" == file ] && rm -rf ${file}/x"] {
            let e = cmd("/p", c).unwrap_err(); assert!(e.contains("${") && e.contains("Tern"), "{c}: {e}");
        }
        assert!(cmd("/", "x ${workspaceFolderBasename}").unwrap_err().contains("empty")); assert_eq!(cmd("/", "ls ${workspaceFolder}").unwrap(), "ls /");
        assert_eq!(cmd("/p", "bash -c 'rm -rf ${workspaceFolder}/build'").unwrap(), "bash -c 'rm -rf /p/build'");
        assert_eq!(cmd("/p", "a ${env:FOO} \"${env:FOO}\" '${env:FOO}/x'").unwrap(), "a ${FOO} \"${FOO}\" ''\"${FOO}\"'/x'");
    }
    /// Every other name goes to the shell as it is written, whatever the command looks like, as in a terminal.
    #[test]
    fn every_other_name_is_the_shells() {
        for c in ["echo web | read out; rm -rf ${out}/x", "A=1 \\\nout=dist; echo ${out}", "echo a && \\\nout=dist && echo ${out}", "out=My\\ Dir; echo \"${out}\"", ". ./env.sh; echo ${out}", "rm -rf ${out}/dist && vite build --out=dist", "rm -rf ${out:?}/dist", "echo ${OUT} ${out%/} ${port:-80} ${1} ${#} ${@} ${#file}", "echo ${HOME}/x $HOME ${PATH%%:*}",
            "node -e 'for (const f of [1]) console.log(`${f} ${a.b}`)'", "x $'it\\'s ${dir}' \"$HOME\"", "cat <<'EOF'\n${dir} don't\nEOF\nls", "echo \\${file} '\\${file}'", "echo ${folder", "echo it costs 5$", "echo ünï ${HOME}", "x=`echo ${out}`", "input=abc; echo ${input:0:2} ${input}"] { assert_eq!(cmd("/p", c).unwrap(), c); }
        assert_eq!(cmd("/p", "echo ${out} ${cwd}").unwrap(), "echo ${out} /p");
    }
    /// … and so are `${file}` and `${cwd}`, behind the place where the command sets them itself.
    #[test]
    fn a_name_the_command_sets_itself_is_the_shells() {
        for c in ["for file in *; do echo ${file} ${file%.js}; done", "file=web; echo ${file}", "read file; echo ${file}", "ls | while IFS= read -r a file; do echo \"${file}\"; done", "read \\\n file; echo ${file}", "export A=1 file=web && echo ${file}", "(cwd=x; echo ${cwd})", "A=1 file=web; echo ${file}", "local file=a\necho ${file}",
            "file=a; for i in 1 2; do file=b; done; echo ${file}", "bash -c 'for file in *; do echo ${file}; done'", "x=\"$(for file in *; do echo ${file}; done)\"", "if read -r file; then echo ${file}; fi", "declare -r file='a b'; cat <<EOF\n${file}\nEOF", "file=x; echo \"${file}\" '${file}' $(echo ${file})"] { assert_eq!(cmd("/p", c).unwrap(), c); }
        let c = "echo ${file}"; assert_eq!(Vars { root: "/p", set: ["file"].into() }.command(c).unwrap(), c);
    }
    /// Everywhere else they are Tern's, and every other name of the list always is: a shell would put nothing there.
    #[test]
    fn a_name_only_named_in_the_command_is_terns() {
        for (c, want) in [("cwd=${cwd}; rm -rf ${cwd}/dist", "cwd=/p; rm -rf ${cwd}/dist"), ("workspaceFolder=${workspaceFolder} node x.js", "workspaceFolder=/p node x.js"), ("docker run -v ${cwd}:/app -e cwd=/app img", "docker run -v /p:/app -e cwd=/app img"), ("export cwd=\"${cwd}/a\"; ls ${cwd}", "export cwd=\"/p/a\"; ls ${cwd}"),
            ("workspaceFolder=x; ls ${workspaceFolder}", "workspaceFolder=x; ls /p"), ("cwd=/x node a.js; rm -rf ${cwd}/dist", "cwd=/x node a.js; rm -rf /p/dist"), ("(cwd=x); rm -rf ${cwd}/dist", "(cwd=x); rm -rf /p/dist"), ("echo 'cwd=x; cd'; rm -rf ${cwd}/dist", "echo 'cwd=x; cd'; rm -rf /p/dist"),
            ("cat > .env <<EOF\ncwd=x\nEOF\nrm -rf ${cwd}/dist", "cat > .env <<EOF\ncwd=x\nEOF\nrm -rf /p/dist"), ("rm -rf ${cwd}/dist; cwd=x", "rm -rf /p/dist; cwd=x"), ("cwd=a; cwd=${cwd}/b; ls ${cwd}", "cwd=a; cwd=/p/b; ls ${cwd}"), ("ls | cwd=x; ls ${cwd}", "ls | cwd=x; ls /p"), ("# cwd=x\nls ${cwd}", "# cwd=x\nls /p")] { assert_eq!(cmd("/p", c).unwrap(), want, "{c}"); }
        for c in ["rm -rf ${file}/x || echo 'cannot read file'", "echo 'cannot read file'; rm -rf ${file}/x", "rm -rf ${fileDirname}/b; make fileDirname=x", "fileDirname=x; rm -rf ${fileDirname}/b", "make file=web; rm -rf ${file}/x", "echo web | read file; rm -rf ${file}/x", "for file in $(ls); do :; done; rm -rf ${file}/x", "for file in ${file}/*; do :; done",
            "read -p file x; rm -rf ${file}/x", "x --file=a; rm -rf ${file}/x", "file = web; cat ${file}", "file[1]=a; echo ${file[1]}", "echo for file in a; rm -rf ${file}/x"] { assert!(cmd("/p", c).unwrap_err().contains("${file"), "{c}"); }
        // text that is no whole command never makes it stop or loop
        for c in ["'${cwd}", "\"${cwd}", "$(${cwd}", "`${cwd}", "((${cwd}", "x <<${cwd}", "x <<A ${cwd}", "x <<A\n${cwd}", "\\${cwd} ${cwd}\\", "\"\\", "$'\\${cwd}", ") ; done ${cwd} ü'é", "case a in a) ls ${cwd};; esac", "\"$(ü ${cwd}"] { for n in 0..=c.len() { if c.is_char_boundary(n) { let _ = cmd("/p", &format!("{}${{cwd}}", &c[..n])); let _ = cmd("/p", &c[..n]); } } }
    }
    /// What is put in stays one word, whatever stands around it: checked with a real shell.
    #[test]
    fn a_folder_with_signs_is_one_word_everywhere() {
        let root = "/p/it's my $HOME \"x\"";
        for (c, want) in [("printf %s \"$(printf %s ${cwd})\"", "{}"), ("printf %s `printf %s ${cwd}`", ""), ("cat <<EOF\ndon't ${cwd}\nEOF\nprintf %s ${cwd}", "don't {}\n{}"), ("cat <<'EOF'\n${cwd} $x\nEOF", "{} $x\n"), ("cat <<-A <<B\n\t'\n\tA\n${cwd}\nB\necho ${cwd}", "{}\n{}\n"),
            ("# don't\nprintf %s ${cwd}", "{}"), ("echo $((1<<2)) ${cwd}", "4 {}\n"), ("printf %s \"it's ${cwd}\"", "it's {}"), ("printf %s 'a \\'${cwd}", "a \\{}"), ("cat <<< ${cwd}", "{}\n"), ("printf %s $'it\\'s ${cwd}'", "it's {}")] {
            let o = std::process::Command::new("/bin/bash").args(["-c", &cmd(root, c).unwrap()]).output().unwrap(); assert!(o.stderr.is_empty(), "{c}: {}", String::from_utf8_lossy(&o.stderr));
            if !want.is_empty() { assert_eq!(String::from_utf8_lossy(&o.stdout), want.replace("{}", root), "{c}\n{}", cmd(root, c).unwrap()); }
        }
    }
    /// A command an older Tern on another machine sent with its `${…}` in it.
    #[test]
    fn a_command_from_another_machine_is_checked_too() {
        assert!(refused(&checked("/p", "php ${file}")).unwrap().contains("${file}")); assert_eq!(checked("/p", "ls ${workspaceFolder}/x ${HOME}"), "ls /p/x ${HOME}");
        for c in ["npm run dev", "(export port=1 file='a b'; echo ${port} ${file}\n)", refusal("no ${file}").as_str()] { assert_eq!(checked("/p", c), c); }
    }
    #[test]
    fn a_folder_or_a_value_is_one_word() {
        let v = vars("/a b"); let v = |s: &str, pre: &str| v.one(s, pre);
        assert_eq!(v("web", "/a b/").unwrap(), "'/a b/web'"); assert_eq!(v("${workspaceFolder}/web", "/a b/").unwrap(), "'/a b/web'");
        assert_eq!(v("${HOME}/x y", "/a b/").unwrap(), "\"${HOME}\"'/x y'"); assert_eq!(v("${env:OUT}", "").unwrap(), "\"${OUT}\"");
        assert_eq!(v("dev", "").unwrap(), "dev"); assert_eq!(v("", "").unwrap(), "''"); assert_eq!(v("${out}/x", "/a b/").unwrap(), "\"${out}\"/x"); assert!(v("${file}/x", "").is_err() && v("${a:-${file}}", "").is_err() && v("${a:-x", "").is_err());
        // a default works here as in a command: checked with a real shell
        for (s, want) in [("${port_of_x:-80}", "80"), ("a ${port_of_x:-b ${workspaceFolder}} d", "a b /a b d"), ("${port_of_x:-${other_x:-7}}", "7")] {
            let o = std::process::Command::new("/bin/sh").args(["-c", &format!("export V={}; printf %s \"$V\"", v(s, "").unwrap())]).output().unwrap(); assert_eq!(String::from_utf8_lossy(&o.stdout), want, "{}", v(s, "").unwrap());
        }
    }
    #[test]
    fn a_refusal_says_why_and_fails() {
        let why = "it's ${x}, `y` and $(z)"; let c = refusal(why);
        let o = std::process::Command::new("/bin/sh").args(["-c", &format!("{c} && echo went on")]).output().unwrap();
        assert!(!o.status.success() && o.stdout.is_empty()); assert_eq!(String::from_utf8_lossy(&o.stderr), format!("Not run: {why}\n"));
        assert_eq!(refused(&c).unwrap(), why); assert!(refused("npm start").is_none());
    }
}
